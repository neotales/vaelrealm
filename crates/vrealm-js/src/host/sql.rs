//! The `vael:realm/sql` host module.
//!
//! Backed by `neotales-dbapi-postgres`. Only the explicit loopback-plaintext
//! constructor is offered: this layer never invents TLS trust roots. Connection
//! passwords are materialized in Rust from secret handles before the pool is
//! built, and every statement records a telemetry span.
//!
//! [`run_set_role_password`] exists because `ALTER ROLE ... PASSWORD` cannot
//! take a bind parameter. It validates and quotes the role name and escapes the
//! secret literal inside Rust, and never returns the plaintext to JavaScript.

use std::sync::Arc;
use std::time::Duration;

use neotales_dbapi::{
    DbType, Parameter, Pool, QueryOptions, Row, RowLimit, TxOptions, Value as DbValue,
};
use neotales_dbapi_postgres::{Config, PoolOptions, PostgresPool, Profile};
use serde_json::Value;
use vaeljs_lite_core::{HostError, HostModule, HostValue};
use vrealm_core::TelemetryEvent;

use crate::convert::{host_to_json, json_to_host};
use crate::host::RealmHostState;

mod mssql;

const NATIVE: &str = "vael:realm/sql";
const STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_GRACE: Duration = Duration::from_secs(5);
const POOL_IDLE_TTL: Duration = Duration::from_secs(30);
const FETCH_ROWS: usize = 10_000;
const FETCH_BYTES: usize = 64 * 1024 * 1024;

/// Builds the `vael:realm/sql` module.
pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    let exec_state = Arc::clone(&state);
    let query_state = Arc::clone(&state);
    let role_password_state = Arc::clone(&state);
    let mssql_exec = Arc::clone(&state);
    let mssql_query = Arc::clone(&state);
    let mssql_login = Arc::clone(&state);
    HostModule::new(NATIVE)
        .with_async_fn("pgExec", move |_ctx, args| {
            let state = Arc::clone(&exec_state);
            async move { dispatch(state.as_ref(), false, args).await }
        })
        .with_async_fn("pgQuery", move |_ctx, args| {
            let state = Arc::clone(&query_state);
            async move { dispatch(state.as_ref(), true, args).await }
        })
        .with_async_fn("pgSetRolePassword", move |_ctx, args| {
            let state = Arc::clone(&role_password_state);
            async move { dispatch_set_role_password(state.as_ref(), args).await }
        })
        .with_async_fn("mssqlExec", move |_ctx, args| {
            let state = Arc::clone(&mssql_exec);
            async move { mssql::dispatch(&state, false, args).await }
        })
        .with_async_fn("mssqlQuery", move |_ctx, args| {
            let state = Arc::clone(&mssql_query);
            async move { mssql::dispatch(&state, true, args).await }
        })
        .with_async_fn("mssqlLogin", move |_ctx, args| {
            let state = Arc::clone(&mssql_login);
            async move { mssql::login(&state, args).await }
        })
        .with_esm_wrapper(ESM_WRAPPER)
}

async fn dispatch(
    state: &RealmHostState,
    query: bool,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let operation = if query { "pgQuery" } else { "pgExec" };
    state.authorize_remote(query)?;
    dispatch_traced(state, operation, run(state, query, args)).await
}

async fn dispatch_set_role_password(
    state: &RealmHostState,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    state.authorize_remote(false)?;
    dispatch_traced(
        state,
        "pgSetRolePassword",
        run_set_role_password(state, args),
    )
    .await
}

async fn dispatch_traced(
    state: &RealmHostState,
    operation: &str,
    future: impl std::future::Future<Output = Result<HostValue, HostError>>,
) -> Result<HostValue, HostError> {
    let started = std::time::Instant::now();
    state.telemetry.record(TelemetryEvent::SpanStart {
        name: format!("sql.{operation}"),
        attributes: presentation(operation),
    });
    let result = future.await;
    state.telemetry.record(TelemetryEvent::SpanEnd {
        name: format!("sql.{operation}"),
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ok: result.is_ok(),
        error: result.as_ref().err().map(|error| error.message.clone()),
        attributes: presentation(operation),
    });
    result
}

async fn run(
    state: &RealmHostState,
    query: bool,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let connection = args
        .first()
        .map(host_to_json)
        .transpose()
        .map_err(|message| HostError::with_code("SQL_INVALID", message))?
        .ok_or_else(|| HostError::type_error("pg operation requires a connection object"))?;
    let materialized = state
        .resolve_value(&connection)
        .map_err(|message| HostError::with_code("SQL_SECRET", message))?;
    let statement = args
        .get(1)
        .and_then(HostValue::as_str)
        .ok_or_else(|| HostError::type_error("pg operation requires a SQL string"))?
        .to_owned();

    let parameters = match args.get(2).map(host_to_json).transpose() {
        Ok(Some(Value::Array(items))) => {
            items.iter().map(parameter).collect::<Result<Vec<_>, _>>()?
        }
        Ok(Some(Value::Null)) | Ok(None) => Vec::new(),
        Ok(Some(_)) => {
            return Err(HostError::type_error("params must be an array"));
        }
        Err(message) => return Err(HostError::with_code("SQL_INVALID", message)),
    };

    let pool = connect(&materialized)?;
    let mut session = pool
        .acquire_async()
        .await
        .map_err(|error| db_error(state, &error))?;

    let result = if query {
        let options = QueryOptions::new().bind_vec(parameters).limit(
            RowLimit::new(FETCH_ROWS, FETCH_BYTES).map_err(|error| db_error(state, &error))?,
        );
        // PostgreSQL enforces read-only semantics, including CTEs and functions;
        // never infer safety from a SQL prefix.
        let mut transaction = session
            .begin_async(TxOptions::new().with_read_only(Some(true)))
            .await
            .map_err(|error| db_error(state, &error))?;
        let fetched = transaction
            .fetch_all_async(&statement, options)
            .await
            .map_err(|error| db_error(state, &error));
        let rollback = transaction
            .rollback_async()
            .await
            .map_err(|error| db_error(state, &error));
        fetched.and_then(|rows| {
            rollback?;
            let rows: Vec<Value> = rows.iter().map(row_to_json).collect::<Result<_, _>>()?;
            Ok(json_to_host(&serde_json::json!({ "rows": rows })))
        })
    } else {
        let options = QueryOptions::new().bind_vec(parameters);
        let affected = session
            .execute_async(&statement, options)
            .await
            .map_err(|error| db_error(state, &error))?;
        Ok(json_to_host(
            &serde_json::json!({ "rowsAffected": affected }),
        ))
    };

    drop(session);
    let cleanup = pool
        .wait_for_cleanup()
        .await
        .map_err(|error| db_error(state, &error));
    pool.close();
    cleanup?;
    result
}

/// Sets a role password without ever returning or logging the plaintext.
///
/// `PostgreSQL` does not accept bind parameters in `ALTER ROLE`, so both the
/// role name and the password are rendered into the statement after strict
/// validation and quoting. The caller never receives the plaintext back.
async fn run_set_role_password(
    state: &RealmHostState,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let connection = args
        .first()
        .map(host_to_json)
        .transpose()
        .map_err(|message| HostError::with_code("SQL_INVALID", message))?
        .ok_or_else(|| HostError::type_error("pgSetRolePassword requires a connection object"))?;
    let role = match args.get(1) {
        Some(HostValue::String(text)) => text.clone(),
        _ => {
            return Err(HostError::type_error(
                "pgSetRolePassword requires a role name",
            ));
        }
    };
    let password_raw = args
        .get(2)
        .map(host_to_json)
        .transpose()
        .map_err(|message| HostError::with_code("SQL_INVALID", message))?
        .ok_or_else(|| HostError::type_error("pgSetRolePassword requires a password"))?;

    validate_role_name(&role)?;
    let materialized = state
        .resolve_value(&connection)
        .map_err(|message| HostError::with_code("SQL_SECRET", message))?;

    // The resolved password stays inside this block. Only the escaped
    // statement leaves it, and the plaintext is never returned or logged.
    let statement = {
        let password = state
            .resolve_value(&password_raw)
            .map_err(|message| HostError::with_code("SQL_SECRET", message))?;
        let Some(text) = password.as_str() else {
            return Err(HostError::type_error(
                "pgSetRolePassword requires a string password",
            ));
        };
        if text.contains('\0') {
            return Err(HostError::with_code(
                "SQL_PASSWORD",
                "a PostgreSQL password cannot contain a NUL character",
            ));
        }
        format!(
            "ALTER ROLE {} WITH PASSWORD {}",
            quote_ident(&role),
            quote_literal(text)
        )
    };

    let pool = connect(&materialized)?;
    let mut session = pool
        .acquire_async()
        .await
        .map_err(|error| db_error(state, &error))?;
    let affected = session
        .execute_async(&statement, QueryOptions::new())
        .await
        .map_err(|error| db_error(state, &error))?;
    drop(session);
    let cleanup = pool
        .wait_for_cleanup()
        .await
        .map_err(|error| db_error(state, &error));
    pool.close();
    cleanup?;
    Ok(json_to_host(
        &serde_json::json!({ "rowsAffected": affected }),
    ))
}

fn validate_role_name(role: &str) -> Result<(), HostError> {
    if role.is_empty() || role.chars().any(|ch| ch.is_control()) {
        return Err(HostError::with_code(
            "SQL_ROLE",
            "role name must be a non-empty identifier without control characters",
        ));
    }
    Ok(())
}

fn quote_ident(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn quote_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn connect(connection: &Value) -> Result<PostgresPool, HostError> {
    let Some(object) = connection.as_object() else {
        return Err(HostError::type_error("connection must be an object"));
    };
    let host = object
        .get("host")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::type_error("connection requires a `host`"))?;
    let user = object
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::type_error("connection requires a `user`"))?;
    let database = object
        .get("database")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::type_error("connection requires a `database`"))?;
    let password = object
        .get("password")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let port = object
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .unwrap_or(5432);
    let allow_loopback = object
        .get("allowLoopbackPlaintext")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !allow_loopback {
        return Err(HostError::with_code(
            "SQL_TLS",
            "this layer supports only numeric loopback plaintext connections; set allowLoopbackPlaintext",
        ));
    }

    let mut config = Config::new();
    config.host(host);
    config.port(port);
    config.user(user);
    config.password(password);
    config.dbname(database);

    let profile = Profile::normal(STATEMENT_TIMEOUT, CANCEL_GRACE)
        .map_err(|error| HostError::with_code("SQL_POLICY", error.to_string()))?;
    let policy = PoolOptions::new(1, profile, POOL_IDLE_TTL)
        .map_err(|error| HostError::with_code("SQL_POLICY", error.to_string()))?;
    PostgresPool::plaintext_loopback(config, policy)
        .map_err(|error| HostError::with_code("SQL_CONNECT", error.to_string()))
}

fn parameter(value: &Value) -> Result<Parameter, HostError> {
    let parameter = match value {
        Value::Null => Parameter::new(DbType::Untyped, DbValue::Null(DbType::Untyped)),
        Value::Bool(flag) => Parameter::new(DbType::Bool, DbValue::Bool(*flag)),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                Parameter::new(DbType::I64, DbValue::I64(integer))
            } else {
                let float = number.as_f64().unwrap_or_default();
                Parameter::new(DbType::F64, DbValue::F64(float))
            }
        }
        Value::String(text) => Parameter::new(DbType::Text, DbValue::Text(text.clone())),
        other => Parameter::new(DbType::Json, DbValue::Json(other.to_string())),
    };
    parameter.map_err(|error| HostError::with_code("SQL_PARAM", error.to_string()))
}

fn row_to_json(row: &Row) -> Result<Value, HostError> {
    let mut map = serde_json::Map::new();
    for (name, value) in row.columns() {
        map.insert(name.to_owned(), db_value_to_json(value)?);
    }
    Ok(Value::Object(map))
}

fn db_value_to_json(value: &DbValue) -> Result<Value, HostError> {
    Ok(match value {
        DbValue::Null(_) => Value::Null,
        DbValue::Bool(flag) => Value::Bool(*flag),
        DbValue::I64(integer) => Value::from(*integer),
        DbValue::F64(float) => serde_json::Number::from_f64(*float)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        DbValue::Text(text) => Value::String(text.clone()),
        DbValue::Bytes(bytes) => {
            Value::Array(bytes.iter().map(|byte| Value::from(*byte)).collect())
        }
        DbValue::Uuid(bytes) => Value::String(
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        ),
        DbValue::Date(days) => Value::from(*days),
        DbValue::Timestamp(micros) | DbValue::TimestampTz(micros) => Value::from(*micros),
        DbValue::Decimal(text) => Value::String(text.clone()),
        DbValue::Json(text) => {
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.clone()))
        }
        _ => {
            return Err(HostError::with_code(
                "SQL_VALUE",
                "unsupported database value type",
            ));
        }
    })
}

fn db_error(state: &RealmHostState, error: &impl std::fmt::Display) -> HostError {
    HostError::with_code("SQL_ERROR", state.scrub(&error.to_string()))
}

fn presentation(operation: &str) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([("sql.op".to_owned(), operation.to_owned())])
}

const ESM_WRAPPER: &str = r#"
import * as native from "vael-host-native:vael:realm/sql";

export const sql = {
    pgExec: (conn, query, params) => native.pgExec(conn, query, params),
    pgQuery: (conn, query, params) => native.pgQuery(conn, query, params),
    pgSetRolePassword: (conn, roleName, password) => native.pgSetRolePassword(conn, roleName, password),
    mssqlExec: (conn, query, params) => native.mssqlExec(conn, query, params),
    mssqlQuery: (conn, query, params) => native.mssqlQuery(conn, query, params),
    mssqlLogin: (conn, name, password, create) => native.mssqlLogin(conn, name, password, create),
};
"#;
