//! SQL Server has no read-only transactions. Observation uses a deliberately
//! small SELECT grammar, not prefix detection; arbitrary SQL is mutation-only.

use neotales_dbapi::{Pool, QueryOptions, RowLimit};
use neotales_dbapi_mssql::{MssqlConfig, MssqlPoolProvider, MssqlTls};
use serde::Deserialize;

use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Connection {
    host: String,
    port: Option<u16>,
    user: String,
    password: String,
    database: String,
    #[serde(default)]
    allow_loopback_plaintext: bool,
    #[serde(default)]
    insecure_skip_verify: bool,
}

pub(super) async fn dispatch(
    state: &RealmHostState,
    query: bool,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    state.authorize_remote(query)?;
    dispatch_traced(
        state,
        if query { "mssqlQuery" } else { "mssqlExec" },
        run(state, query, args),
    )
    .await
}

async fn connect(
    state: &RealmHostState,
    value: &HostValue,
) -> Result<MssqlPoolProvider, HostError> {
    let raw = host_to_json(value).map_err(|_| invalid())?;
    let raw = state.resolve_value(&raw).map_err(|_| {
        HostError::with_code("SQL_SECRET", "could not resolve connection secret handle")
    })?;
    let opts: Connection = serde_json::from_value(raw).map_err(|_| invalid())?;
    if opts.allow_loopback_plaintext && opts.insecure_skip_verify {
        return Err(invalid());
    }
    let tls = if opts.allow_loopback_plaintext {
        MssqlTls::PlaintextLoopbackOnly
    } else if opts.insecure_skip_verify {
        MssqlTls::Insecure
    } else {
        MssqlTls::VerifyIdentity
    };
    let config = MssqlConfig::new(
        opts.host,
        opts.port.unwrap_or(1433),
        opts.user,
        opts.password,
        opts.database,
    )
    .tls(tls)
    .max_connections(1)
    .acquire_timeout(Duration::from_secs(5));
    MssqlPoolProvider::connect(config)
        .await
        .map_err(|e| db_error(state, &e))
}

async fn run(
    state: &RealmHostState,
    query: bool,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let statement = args
        .get(1)
        .and_then(HostValue::as_str)
        .ok_or_else(invalid)?;
    if query {
        validate_select(statement)?;
    }
    let raw = args
        .get(2)
        .map(host_to_json)
        .transpose()
        .map_err(|_| invalid())?
        .unwrap_or(Value::Null);
    let raw = state.resolve_value(&raw).map_err(|_| {
        HostError::with_code("SQL_SECRET", "could not resolve parameter secret handle")
    })?;
    let parameters = match raw {
        Value::Null => Vec::new(),
        Value::Array(items) => items.iter().map(parameter).collect::<Result<Vec<_>, _>>()?,
        _ => return Err(invalid()),
    };
    let pool = connect(state, args.first().ok_or_else(invalid)?).await?;
    // Cleanup is outside the fallible operation: every error closes the pool.
    let result = tokio::time::timeout(STATEMENT_TIMEOUT, async {
        let mut session = pool
            .acquire_async()
            .await
            .map_err(|e| db_error(state, &e))?;
        if query {
            let rows = session
                .fetch_all_async(
                    statement,
                    QueryOptions::new().bind_vec(parameters).limit(
                        RowLimit::new(FETCH_ROWS, FETCH_BYTES).map_err(|e| db_error(state, &e))?,
                    ),
                )
                .await
                .map_err(|e| db_error(state, &e))?;
            let rows: Vec<_> = rows.iter().map(row_to_json).collect::<Result<_, _>>()?;
            Ok(json_to_host(&serde_json::json!({ "rows": rows })))
        } else {
            // The driver's restricted execute grammar excludes database/login
            // DDL. Its trusted-script API accepts these, but cannot bind values.
            let words: Vec<_> = statement
                .split_whitespace()
                .take(2)
                .map(str::to_ascii_uppercase)
                .collect();
            let admin_ddl = matches!(
                words.first().map(String::as_str),
                Some("CREATE" | "ALTER" | "DROP")
            ) && matches!(
                words.get(1).map(String::as_str),
                Some("DATABASE" | "LOGIN" | "AUTHORIZATION")
            );
            let affected = if admin_ddl {
                if !parameters.is_empty() {
                    return Err(invalid());
                }
                session
                    .execute_trusted_script_async(statement, QueryOptions::new())
                    .await
                    .map_err(|e| db_error(state, &e))?;
                0
            } else {
                session
                    .execute_async(statement, QueryOptions::new().bind_vec(parameters))
                    .await
                    .map_err(|e| db_error(state, &e))?
            };
            Ok(json_to_host(
                &serde_json::json!({ "rowsAffected": affected }),
            ))
        }
    })
    .await
    .map_err(|_| {
        HostError::with_code(
            "SQL_TIMEOUT",
            "SQL deadline exceeded; write outcome may be unknown",
        )
    })
    .and_then(|r| r);
    pool.close().await;
    result
}

/// SQL Server password DDL cannot bind a parameter; render only inside Rust.
pub(super) async fn login(
    state: &RealmHostState,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    state.authorize_remote(false)?;
    dispatch_traced(state, "mssqlLogin", async {
        let name = args
            .get(1)
            .and_then(HostValue::as_str)
            .ok_or_else(invalid)?;
        validate_role_name(name)?;
        let password = host_to_json(args.get(2).ok_or_else(invalid)?).map_err(|_| invalid())?;
        let password = state.resolve_value(&password).map_err(|_| invalid())?;
        let password = password
            .as_str()
            .filter(|s| !s.contains('\0'))
            .ok_or_else(invalid)?;
        let create = match args.get(3) {
            Some(HostValue::Bool(value)) => *value,
            _ => return Err(invalid()),
        };
        let statement = format!(
            "{} LOGIN [{}] WITH PASSWORD = N{}",
            if create { "CREATE" } else { "ALTER" },
            name.replace(']', "]]"),
            quote_literal(password)
        );
        let call = vec![
            args.first().ok_or_else(invalid)?.clone(),
            HostValue::String(statement),
        ];
        run(state, false, call).await
    })
    .await
}

fn invalid() -> HostError {
    HostError::with_code("SQL_INVALID", "invalid SQL Server arguments")
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Ident,
    Scalar,
    Dot,
    Comma,
    Star,
    Compare,
}

fn readonly_error() -> HostError {
    HostError::with_code(
        "SQL_READ_ONLY",
        "mssqlQuery supports only simple SELECT projections, FROM, and comparison predicates",
    )
}

fn tokens(sql: &str) -> Result<Vec<Token>, HostError> {
    let mut chars = sql.chars().peekable();
    let mut out = Vec::new();
    while let Some(ch) = chars.next() {
        match ch {
            c if c.is_whitespace() => {}
            '[' | '\'' => {
                let close = if ch == '[' { ']' } else { '\'' };
                loop {
                    let c = chars.next().ok_or_else(readonly_error)?;
                    if c == '\0' {
                        return Err(readonly_error());
                    }
                    if c == close {
                        if chars.peek() == Some(&close) {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                }
                out.push(if ch == '[' {
                    Token::Ident
                } else {
                    Token::Scalar
                });
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut word = String::from(c);
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
                {
                    word.push(chars.next().ok_or_else(readonly_error)?);
                }
                out.push(Token::Word(word.to_ascii_uppercase()));
            }
            '@' => {
                if !matches!(chars.next(), Some('P' | 'p')) {
                    return Err(readonly_error());
                }
                let mut digits = 0;
                while chars.peek().is_some_and(char::is_ascii_digit) {
                    chars.next();
                    digits += 1;
                }
                if digits == 0 {
                    return Err(readonly_error());
                }
                out.push(Token::Scalar);
            }
            c if c.is_ascii_digit() => {
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_digit() || *c == '.')
                {
                    chars.next();
                }
                out.push(Token::Scalar);
            }
            '.' => out.push(Token::Dot),
            ',' => out.push(Token::Comma),
            '*' => out.push(Token::Star),
            '=' => out.push(Token::Compare),
            '<' | '>' => {
                if chars.peek() == Some(&'=') || ch == '<' && chars.peek() == Some(&'>') {
                    chars.next();
                }
                out.push(Token::Compare);
            }
            _ => return Err(readonly_error()),
        }
        if out.len() > 4096 {
            return Err(readonly_error());
        }
    }
    Ok(out)
}

struct SelectParser {
    tokens: std::collections::VecDeque<Token>,
}

impl SelectParser {
    fn word(&mut self, word: &str) -> bool {
        if self.tokens.front() == Some(&Token::Word(word.into())) {
            self.tokens.pop_front();
            true
        } else {
            false
        }
    }
    fn take(&mut self, token: Token) -> bool {
        if self.tokens.front() == Some(&token) {
            self.tokens.pop_front();
            true
        } else {
            false
        }
    }
    fn ident(&mut self) -> Result<(), HostError> {
        match self.tokens.pop_front() {
            Some(Token::Ident) => Ok(()),
            Some(Token::Word(word))
                if !matches!(
                    word.as_str(),
                    "SELECT"
                        | "FROM"
                        | "WHERE"
                        | "AS"
                        | "AND"
                        | "OR"
                        | "INTO"
                        | "UNION"
                        | "EXEC"
                        | "INSERT"
                        | "UPDATE"
                        | "DELETE"
                        | "DROP"
                        | "CREATE"
                        | "ALTER"
                        | "SET"
                        | "OUTPUT"
                        | "OPTION"
                        | "WITH"
                        | "FOR"
                ) =>
            {
                Ok(())
            }
            _ => Err(readonly_error()),
        }
    }
    fn object(&mut self) -> Result<(), HostError> {
        self.ident()?;
        while self.take(Token::Dot) {
            self.ident()?;
        }
        Ok(())
    }
    fn scalar(&mut self) -> Result<(), HostError> {
        if self.take(Token::Scalar) || self.word("NULL") {
            Ok(())
        } else {
            Err(readonly_error())
        }
    }
}

fn validate_select(sql: &str) -> Result<(), HostError> {
    let mut parser = SelectParser {
        tokens: tokens(sql)?.into(),
    };
    if !parser.word("SELECT") {
        return Err(readonly_error());
    }
    if !parser.take(Token::Star) {
        loop {
            if parser.tokens.front() == Some(&Token::Scalar) {
                parser.scalar()?;
            } else {
                parser.object()?;
            }
            if parser.word("AS") {
                parser.ident()?;
            }
            if !parser.take(Token::Comma) {
                break;
            }
        }
    }
    if parser.word("FROM") {
        parser.object()?;
    }
    if parser.word("WHERE") {
        loop {
            parser.object()?;
            if parser.word("IS") {
                parser.word("NOT");
                if !parser.word("NULL") {
                    return Err(readonly_error());
                }
            } else {
                if !parser.take(Token::Compare) {
                    return Err(readonly_error());
                }
                parser.scalar()?;
            }
            if !parser.word("AND") && !parser.word("OR") {
                break;
            }
        }
    }
    if parser.tokens.is_empty() {
        Ok(())
    } else {
        Err(readonly_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observation_grammar_rejects_all_mutation_escape_routes() {
        for sql in [
            "SELECT name FROM sys.databases WHERE name = @P1",
            "SELECT 1 AS value",
            "SELECT [x]]y] FROM [t] WHERE name = 'a''b' AND id > 1",
        ] {
            assert!(validate_select(sql).is_ok(), "{sql}");
        }
        for sql in [
            "SELECT * INTO stolen FROM source",
            "SELECT 1; DROP TABLE t",
            "SELECT dbo.mutate()",
            "WITH x AS (DELETE FROM t OUTPUT *) SELECT * FROM x",
            "SELECT * FROM OPENROWSET('x')",
            "SELECT * FROM t WITH (UPDLOCK)",
            "SELECT * FROM t WHERE x = 1 UPDATE t SET x = 2",
            "SELECT 1 -- comment\rDELETE FROM t",
            "EXEC p",
            "DELETE FROM t",
            "SELECT * FROM t UNION SELECT 1",
            "SELECT * FROM t WHERE x = @x",
            "SELECT * FROM t WHERE x = 'unterminated",
        ] {
            assert!(validate_select(sql).is_err(), "{sql}");
        }
    }
}
