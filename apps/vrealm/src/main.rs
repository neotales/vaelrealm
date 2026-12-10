//! The `vrealm` command-line interface.
//!
//! The binary is a thin driver over [`vrealm_js::VrealmEngine`]. It owns the
//! identity file and the on-disk scope bootstrap, but every plan, apply, drift,
//! and destroy decision is made by the engine so the CLI and an embedded
//! runtime cannot disagree.

#![forbid(unsafe_code)]

use std::error::Error as StdError;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use vrealm_core::{
    ExecutionMode, NoopTelemetrySink, OnDrift, PlanAction, SecretRedactor, TelemetrySink,
};
use vrealm_js::{ApplyReport, DestroyReport, ExecutionPlan, UnlockedEngineConfig, VrealmEngine};
use vrealm_state::{
    AgeParty, KeyProvider, KeyProviderKind, LocalFsBackend, ProviderEnvironment, ResourceIndex,
    ScopeDek, ScopeKeyContext, ScopeKeyring, StateBackend, key_provider,
};
use zeroize::Zeroizing;

/// Default entry module, relative to the working directory.
const DEFAULT_ENTRY: &str = "vrealm.ts";
/// Default identity path, relative to the working directory.
const DEFAULT_IDENTITY: &str = ".vrealm/identity.age";
/// Starter module written by `vrealm init`.
const STARTER_ENTRY: &str = r#"import { realm } from "vael:realm";

// Register resources here and export the values other stages should consume.
// realm.resource("project/thing", {
//     type: "example.thing",
//     inputs: { name: "thing" },
//     async create({ inputs }) { return { outputs: { name: inputs.name } }; },
//     async read() { return { exists: false }; },
//     async delete() {},
// });

realm.export({});
"#;

type Result<T> = std::result::Result<T, Box<dyn StdError>>;

#[derive(Debug, Parser)]
#[command(
    name = "vrealm",
    version,
    about = "Plan, apply, and observe stateful infrastructure",
    long_about = None
)]
struct Cli {
    /// Age identity file. Defaults to $VREALM_AGE_IDENTITY, then `.vrealm/identity.age`.
    #[arg(long, global = true, value_name = "PATH")]
    identity: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Initialize a scope ID, DEK provider, and starter module.
    Init(InitArgs),
    /// List or add scope DEK encryption providers without rewriting resources.
    Key(KeyArgs),
    /// Show what apply would change without mutating anything.
    Plan(PlanArgs),
    /// Converge remote state to the module.
    Apply(ApplyArgs),
    /// Report drift and optionally exit non-zero.
    Drift(DriftArgs),
    /// Delete every resource in the scope.
    Destroy(DestroyArgs),
    /// Inspect or rebuild local state.
    State(StateArgs),
    /// Remove a scope lock regardless of its owner.
    ForceUnlock(ForceUnlockArgs),
}

#[derive(Debug, Args)]
struct InitArgs {
    /// Directory that receives `.vrealm/` and `state/`.
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// Scope DEK envelope provider (otherwise resolve from the environment).
    #[arg(long)]
    key_provider: Option<KeyProviderKind>,
    #[command(flatten)]
    scope: ScopeArgs,
}

#[derive(Debug, Args)]
struct KeyArgs {
    #[arg(long, global = true, default_value = "default")]
    project: String,
    #[arg(long, global = true, default_value = "default")]
    stage: String,
    #[command(subcommand)]
    command: KeyCommand,
}

#[derive(Debug, Subcommand)]
enum KeyCommand {
    List,
    Add { provider: KeyProviderKind },
}

#[derive(Debug, Args)]
struct ScopeArgs {
    /// Project scope, the first state path segment.
    #[arg(long, default_value = "default")]
    project: String,
    /// Stage scope, the second state path segment.
    #[arg(long, default_value = "default")]
    stage: String,
}

#[derive(Debug, Args)]
struct PlanArgs {
    /// Entry module. Defaults to `vrealm.ts`.
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,
    #[command(flatten)]
    scope: ScopeArgs,
    #[arg(long, value_enum, default_value = "reconcile")]
    mode: PlanModeArg,
    #[arg(long = "on-drift", value_enum, default_value = "autofix")]
    on_drift: DriftModeArg,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct ApplyArgs {
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,
    #[command(flatten)]
    scope: ScopeArgs,
    #[arg(long, value_enum, default_value = "reconcile")]
    mode: ApplyModeArg,
    #[arg(long = "on-drift", value_enum, default_value = "autofix")]
    on_drift: DriftModeArg,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct DriftArgs {
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,
    #[command(flatten)]
    scope: ScopeArgs,
    /// Exit with code 2 when any drift or missing resource is found.
    #[arg(long = "exit-code")]
    exit_code: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct DestroyArgs {
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,
    #[command(flatten)]
    scope: ScopeArgs,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct ForceUnlockArgs {
    #[command(flatten)]
    scope: ScopeArgs,
}

#[derive(Debug, Args)]
struct StateArgs {
    /// Project scope, the first state path segment.
    #[arg(long, global = true, default_value = "default")]
    project: String,
    /// Stage scope, the second state path segment.
    #[arg(long, global = true, default_value = "default")]
    stage: String,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: StateCommand,
}

#[derive(Debug, Subcommand)]
enum StateCommand {
    /// Print scope metadata, including its immutable stateId.
    Info,
    /// Forget a tracked resource without deleting its remote object.
    Forget {
        /// Fully-qualified resource name.
        fqn: String,
    },
    /// List tracked fully-qualified names.
    List,
    /// Print one stored resource document (secrets remain sealed).
    Show {
        /// Fully-qualified resource name.
        fqn: String,
    },
    /// Rebuild `.vrealm/index.sqlite` from `state/`.
    RebuildIndex,
    /// Print `exports.json` for the scope.
    Exports,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PlanModeArg {
    Reconcile,
    Strict,
    Observe,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ApplyModeArg {
    Reconcile,
    Strict,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DriftModeArg {
    Autofix,
    Error,
    Observe,
}

impl From<PlanModeArg> for ExecutionMode {
    fn from(value: PlanModeArg) -> Self {
        match value {
            PlanModeArg::Reconcile => Self::Reconcile,
            PlanModeArg::Strict => Self::Strict,
            PlanModeArg::Observe => Self::Observe,
        }
    }
}

impl From<ApplyModeArg> for ExecutionMode {
    fn from(value: ApplyModeArg) -> Self {
        match value {
            ApplyModeArg::Reconcile => Self::Reconcile,
            ApplyModeArg::Strict => Self::Strict,
        }
    }
}

impl From<DriftModeArg> for OnDrift {
    fn from(value: DriftModeArg) -> Self {
        match value {
            DriftModeArg::Autofix => Self::Autofix,
            DriftModeArg::Error => Self::Error,
            DriftModeArg::Observe => Self::Observe,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("vrealm: could not start the runtime: {error}");
            return ExitCode::from(1);
        }
    };
    let mut redactor = None;
    match runtime.block_on(run(cli, &mut redactor)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!(
                "vrealm: {}",
                render_error(error.as_ref(), redactor.as_deref())
            );
            ExitCode::from(1)
        }
    }
}

fn render_error(error: &dyn StdError, redactor: Option<&SecretRedactor>) -> String {
    let text = error.to_string();
    match redactor {
        Some(redactor) => redactor.scrub(&text),
        None => text,
    }
}

async fn run(cli: Cli, redactor: &mut Option<Arc<SecretRedactor>>) -> Result<ExitCode> {
    match cli.command {
        Command::Init(args) => init(&cli.identity, args).await,
        Command::Key(args) => key(&cli.identity, args).await,
        Command::Plan(args) => plan(&cli.identity, args, redactor).await,
        Command::Apply(args) => apply(&cli.identity, args, redactor).await,
        Command::Drift(args) => drift(&cli.identity, args, redactor).await,
        Command::Destroy(args) => destroy(&cli.identity, args, redactor).await,
        Command::State(args) => state(args),
        Command::ForceUnlock(args) => force_unlock(args),
    }
}

async fn init(identity_override: &Option<PathBuf>, args: InitArgs) -> Result<ExitCode> {
    fs::create_dir_all(&args.dir)?;
    ensure_private_gitignore(&args.dir)?;
    let backend = LocalFsBackend::new(&args.dir);
    let project = args.scope.project.as_str();
    let stage = args.scope.stage.as_str();
    let mut env = ProviderEnvironment::capture();
    if let Some(kind) = args.key_provider {
        env = env.with_provider(kind);
    }
    let lease = backend.acquire_lock(
        project,
        stage,
        "vrealm-init",
        "init",
        std::time::Duration::from_secs(300),
    )?;
    let outcome = async {
        let existing = ScopeKeyring::read(&backend, project, stage)?;
        let existing_meta = backend.read_scope_meta(project, stage)?;
        let existing_exports = backend.read_exports(project, stage)?;
        if existing.is_none()
            && (existing_meta.is_some() || existing_exports.is_some()
                || !backend.list_resources(project, stage)?.is_empty()) {
            return Err(io::Error::other("scope key is missing on an initialized scope; restore the original keyring").into());
        }
        // Preflight legacy exports before installing stateId, which changes how
        // read_exports interprets the reserved member.
        let exports = migration_exports(existing_exports)?;
        let mut meta = existing_meta.unwrap_or_else(|| json!({"kid": format!("dek-{}", now_unix())}));
        let has_id = meta.get("stateId").is_some();
        let state_id = meta.get("stateId").and_then(Value::as_str).map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        let (ring, active) = if let Some(ring) = existing {
            // Authenticate before any metadata/keyring change; never replace a
            // scope DEK when an existing credential is absent or incorrect.
            let (_, active) = key_provider::resolve(&backend, project, stage, identity_override.as_deref(), &env).await?;
            if !has_id && ring.entries.iter().any(|e| e.provider != KeyProviderKind::Age) {
                return Err(io::Error::other("existing non-age keyring has no stateId; explicit rewrapping migration is required").into());
            }
            (ring, active)
        } else {
            let chosen = env.creation_provider()?;
            if chosen == KeyProviderKind::Age {
                ensure_age_identity(&args.dir, identity_override)?;
            }
            let provider = KeyProvider::new(chosen, &env, &args.dir, identity_override.as_deref())?;
            let dek = ScopeDek::generate()?;
            let context = ScopeKeyContext { project, stage, state_id: Some(&state_id) };
            let entry = provider.wrap(&context, &dek).await?;
            (ScopeKeyring { entries: vec![entry], ..ScopeKeyring::default() }, chosen)
        };
        meta.as_object_mut().ok_or_else(|| io::Error::other("scope metadata is not an object"))?
            .insert("stateId".into(), json!(state_id));
        backend.write_scope_meta(project, stage, &meta)?;
        backend.write_scope_keyring(project, stage, &ring)?;
        backend.write_exports(project, stage, &exports)?;
        Ok::<_, Box<dyn StdError>>((state_id, active))
    }.await;
    let released = backend.release_lock(project, stage, &lease);
    let (state_id, active) = outcome?;
    released?;

    let entry = args.dir.join(DEFAULT_ENTRY);
    if !entry.exists() {
        fs::write(&entry, STARTER_ENTRY)?;
    }

    println!(
        "Initialized {} for {}/{}",
        args.dir.display(),
        project,
        stage
    );
    println!("  stateId   {state_id}");
    println!("  provider  {active}");
    println!("  scope     state/{project}/{stage}/scope.keys.json");
    println!("  entry     {}", entry.display());
    Ok(ExitCode::SUCCESS)
}

fn migration_exports(exports: Option<Value>) -> Result<Value> {
    let exports = exports.unwrap_or_else(|| json!({}));
    let map = exports.as_object().ok_or_else(|| {
        io::Error::other("scope exports must be an object before stateId migration")
    })?;
    if map.contains_key("$stateId") {
        return Err(io::Error::other("export name \"$stateId\" is reserved; rename the legacy export before migrating the scope").into());
    }
    Ok(exports)
}

fn ensure_age_identity(root: &Path, identity_override: &Option<PathBuf>) -> Result<()> {
    let source = std::env::var("VREALM_AGE_IDENTITY")
        .ok()
        .map(Zeroizing::new);
    if identity_override.is_none()
        && source
            .as_ref()
            .is_some_and(|s| s.starts_with("AGE-SECRET-KEY-"))
    {
        return Ok(());
    }
    let custom = identity_override.as_ref().cloned().or_else(|| {
        source
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(s.as_str()))
    });
    let path = custom
        .as_ref()
        .map_or_else(|| root.join(DEFAULT_IDENTITY), |path| root.join(path));
    if path.exists() {
        return Ok(());
    }
    if custom.is_some() {
        return Err(io::Error::other("custom identity file must already exist; refusing to generate a private key at an unverified custom path").into());
    }
    if std::env::var_os("VREALM_AGE_RECIPIENTS").is_some() {
        return Ok(());
    }
    let (party, private) = AgeParty::generate_with_private_key()?;
    let private = Zeroizing::new(private);
    write_identity_file(&path, &party, &private)
}

async fn key(identity: &Option<PathBuf>, args: KeyArgs) -> Result<ExitCode> {
    let root = std::env::current_dir()?;
    let backend = LocalFsBackend::new(&root);
    let (project, stage) = (args.project.as_str(), args.stage.as_str());
    if matches!(args.command, KeyCommand::List) {
        let ring = ScopeKeyring::read(&backend, project, stage)?
            .ok_or_else(|| io::Error::other("scope is not initialized"))?;
        for entry in ring.entries {
            println!("{} {}", entry.provider, entry.id);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let KeyCommand::Add { provider: kind } = args.command else {
        unreachable!()
    };
    let lease = backend.acquire_lock(
        project,
        stage,
        "vrealm-key",
        "key-add",
        std::time::Duration::from_secs(300),
    )?;
    let outcome = async {
        let env = ProviderEnvironment::capture();
        let (dek, _) =
            key_provider::resolve(&backend, project, stage, identity.as_deref(), &env).await?;
        let mut ring = ScopeKeyring::read(&backend, project, stage)?
            .ok_or_else(|| io::Error::other("scope is not initialized"))?;
        let mut meta = backend.read_scope_meta(project, stage)?.unwrap_or_else(|| json!({"kid": "dek"}));
        let migrated = meta.get("stateId").is_none();
        let exports = if migrated {
            Some(migration_exports(backend.read_exports(project, stage)?)?)
        } else {
            None
        };
        if migrated {
            if ring.entries.iter().any(|entry| entry.provider != KeyProviderKind::Age) {
                return Err(io::Error::other("existing non-age keyring has no stateId; explicit rewrapping migration is required").into());
            }
            meta.as_object_mut().ok_or_else(|| io::Error::other("scope metadata is not an object"))?
                .insert("stateId".into(), json!(uuid::Uuid::now_v7().to_string()));
        }
        let context = ScopeKeyContext {
            project,
            stage,
            state_id: meta["stateId"].as_str(),
        };
        let provider = KeyProvider::new(kind, &env, &root, identity.as_deref())?;
        ring.entries.push(provider.wrap(&context, &dek).await?);
        if let Some(exports) = exports {
            backend.write_scope_meta(project, stage, &meta)?;
            backend.write_exports(project, stage, &exports)?;
        }
        backend.write_scope_keyring(project, stage, &ring)?;
        Ok::<_, Box<dyn StdError>>(())
    }
    .await;
    let released = backend.release_lock(project, stage, &lease);
    outcome?;
    released?;
    println!("Added {kind}; resource files unchanged.");
    Ok(ExitCode::SUCCESS)
}

fn ensure_private_gitignore(dir: &Path) -> Result<()> {
    let path = dir.join(".gitignore");
    let existing = match fs::read_to_string(&path) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    let mut covered = false;
    for line in existing.lines().map(str::trim) {
        if line == ".vrealm/" || line == "/.vrealm/" {
            covered = true;
        } else if line.starts_with('!') {
            // A later exception may reopen the private directory.
            covered = false;
        }
    }
    if !covered {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        if !existing.is_empty() && !existing.ends_with('\n') {
            writeln!(file)?;
        }
        writeln!(file, ".vrealm/")?;
    }
    Ok(())
}

async fn plan(
    identity_override: &Option<PathBuf>,
    args: PlanArgs,
    redactor: &mut Option<Arc<SecretRedactor>>,
) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
        redactor,
    )
    .await?;
    let plan = engine.plan(args.mode.into(), args.on_drift.into()).await?;
    if args.json {
        print_json(&plan_json(&args.scope, &plan));
    } else {
        print_plan_human(&args.scope, &plan);
    }
    Ok(ExitCode::SUCCESS)
}

async fn apply(
    identity_override: &Option<PathBuf>,
    args: ApplyArgs,
    redactor: &mut Option<Arc<SecretRedactor>>,
) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
        redactor,
    )
    .await?;
    let report = engine.apply(args.mode.into(), args.on_drift.into()).await?;
    if args.json {
        print_json(&apply_json(&args.scope, &report));
    } else {
        print_apply_human(&args.scope, &report);
    }
    Ok(ExitCode::SUCCESS)
}

async fn drift(
    identity_override: &Option<PathBuf>,
    args: DriftArgs,
    redactor: &mut Option<Arc<SecretRedactor>>,
) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
        redactor,
    )
    .await?;
    let plan = engine.drift().await?;
    let drifted = plan.has_drift();
    if args.json {
        let mut body = plan_json(&args.scope, &plan);
        body["drifted"] = Value::Bool(drifted);
        print_json(&body);
    } else {
        let drifted_resources: Vec<_> = plan
            .actions
            .iter()
            .filter(|step| step.remote_drifted)
            .collect();
        if drifted_resources.is_empty() {
            println!(
                "No changes. No remote drift in {}/{}.",
                args.scope.project, args.scope.stage
            );
        } else {
            println!(
                "Remote drift detected in {} resource(s) in {}/{}:",
                drifted_resources.len(),
                args.scope.project,
                args.scope.stage
            );
            for step in drifted_resources {
                println!("  ! {}", step.fqn);
            }
        }
    }
    if args.exit_code && drifted {
        return Ok(ExitCode::from(2));
    }
    Ok(ExitCode::SUCCESS)
}

async fn destroy(
    identity_override: &Option<PathBuf>,
    args: DestroyArgs,
    redactor: &mut Option<Arc<SecretRedactor>>,
) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
        redactor,
    )
    .await?;
    let report = engine.destroy().await?;
    if args.json {
        print_json(&destroy_json(&args.scope, &report));
    } else if report.destroyed.is_empty() {
        println!(
            "Nothing to destroy in {}/{}.",
            args.scope.project, args.scope.stage
        );
    } else {
        println!(
            "Destroyed {} resource(s) in {}/{}:",
            report.records_removed, args.scope.project, args.scope.stage
        );
        for fqn in &report.destroyed {
            println!("  - {fqn}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn state(args: StateArgs) -> Result<ExitCode> {
    let root = std::env::current_dir()?;
    let backend = LocalFsBackend::new(&root);
    let project = args.project.as_str();
    let stage = args.stage.as_str();
    match args.command {
        StateCommand::Info => {
            print_json(
                &backend
                    .read_scope_meta(project, stage)?
                    .unwrap_or_else(|| json!({})),
            );
        }
        StateCommand::Forget { fqn } => {
            let lease = backend.acquire_lock(
                project,
                stage,
                "vrealm-state",
                "forget",
                std::time::Duration::from_secs(300),
            )?;
            let outcome = (|| -> Result<()> {
                if backend.read_resource(project, stage, &fqn)?.is_none() {
                    return Err(io::Error::other("resource is not tracked").into());
                }
                backend.delete_resource(project, stage, &fqn)?;
                backend.write_exports(project, stage, &json!({}))?;
                let mut index = ResourceIndex::open(&root.join(".vrealm/index.sqlite"))?;
                index.rebuild_from_backend(&backend, project, stage)?;
                Ok(())
            })();
            let released = backend.release_lock(project, stage, &lease);
            outcome?;
            released?;
            if args.json {
                print_json(&json!({ "forgotten": fqn, "remoteDeleted": false }));
            } else {
                println!("Forgot {fqn}; remote object was not deleted.");
            }
        }
        StateCommand::List => {
            let names = backend.list_resources(project, stage)?;
            if args.json {
                print_json(&json!({ "resources": names }));
            } else if names.is_empty() {
                println!("No resources in {project}/{stage}.");
            } else {
                for name in &names {
                    println!("{name}");
                }
            }
        }
        StateCommand::Show { fqn } => {
            let Some(body) = backend.read_resource(project, stage, &fqn)? else {
                return Err(io::Error::other(format!(
                    "resource `{fqn}` is not tracked in {project}/{stage}"
                ))
                .into());
            };
            print_json(&body);
        }
        StateCommand::RebuildIndex => {
            let path = root.join(".vrealm").join("index.sqlite");
            let mut index = ResourceIndex::open(&path)?;
            let count = index.rebuild_from_backend(&backend, project, stage)?;
            if args.json {
                print_json(&json!({ "indexed": count }));
            } else {
                println!("Indexed {count} resource(s) in {project}/{stage}.");
            }
        }
        StateCommand::Exports => {
            let body = backend
                .read_exports(project, stage)?
                .unwrap_or_else(|| json!({}));
            print_json(&body);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn force_unlock(args: ForceUnlockArgs) -> Result<ExitCode> {
    let root = std::env::current_dir()?;
    let backend = LocalFsBackend::new(&root);
    backend.force_unlock(&args.scope.project, &args.scope.stage)?;
    println!(
        "Released any lock for {}/{}.",
        args.scope.project, args.scope.stage
    );
    Ok(ExitCode::SUCCESS)
}

fn write_identity_file(path: &Path, party: &AgeParty, private_key: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let public_key = party.public_key()?;
    let body = Zeroizing::new(format!(
        "# vrealm identity\n# public key: {public_key}\n{private_key}\n"
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(body.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

async fn build_engine(
    identity_override: &Option<PathBuf>,
    scope: &ScopeArgs,
) -> Result<VrealmEngine> {
    let root = std::env::current_dir()?;
    let backend = LocalFsBackend::new(&root);
    let (dek, _) = key_provider::resolve_from_env(
        &backend,
        &scope.project,
        &scope.stage,
        identity_override.as_deref(),
    )
    .await?;
    let kid = backend
        .read_scope_meta(&scope.project, &scope.stage)?
        .and_then(|meta| meta["kid"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "dek".into());
    let sink: Arc<dyn TelemetrySink> = Arc::new(NoopTelemetrySink);
    let config = UnlockedEngineConfig {
        project: scope.project.clone(),
        stage: scope.stage.clone(),
        state_root: root,
        dek,
        kid,
        telemetry_sink: sink,
    };
    Ok(VrealmEngine::with_scope_key(config)?)
}

async fn load_engine(
    identity_override: &Option<PathBuf>,
    scope: &ScopeArgs,
    entry: &Path,
    redactor: &mut Option<Arc<SecretRedactor>>,
) -> Result<VrealmEngine> {
    let mut engine = build_engine(identity_override, scope).await?;
    // Keep the shared registrations alive through failures and engine drop.
    *redactor = Some(engine.secret_redactor());
    engine.load(entry).await?;
    Ok(engine)
}

fn action_parts(action: &PlanAction) -> (&'static str, Vec<String>) {
    match action {
        PlanAction::Noop => ("noop", Vec::new()),
        PlanAction::Create => ("create", Vec::new()),
        PlanAction::Update { changed_fields } => ("update", changed_fields.clone()),
        PlanAction::Replace { replace_fields } => ("replace", replace_fields.clone()),
        PlanAction::Delete => ("delete", Vec::new()),
        PlanAction::DriftAutofix { drifted_fields } => ("autofix", drifted_fields.clone()),
        PlanAction::DriftError { drifted_fields } => ("drift-error", drifted_fields.clone()),
        PlanAction::DriftObserved { drifted_fields } => ("drift", drifted_fields.clone()),
    }
}

fn print_plan_human(scope: &ScopeArgs, plan: &ExecutionPlan) {
    println!(
        "Plan for {}/{}: {} resource(s)",
        scope.project,
        scope.stage,
        plan.actions.len()
    );
    let mut counts = std::collections::BTreeMap::new();
    for step in &plan.actions {
        let (label, fields) = action_parts(&step.action);
        *counts.entry(label).or_insert(0usize) += 1;
        if label == "noop" {
            continue;
        }
        let marker = match label {
            "create" => '+',
            "delete" => '-',
            "update" | "autofix" | "replace" => '~',
            _ => '!',
        };
        let detail = if fields.is_empty() {
            String::new()
        } else {
            format!(" ({})", fields.join(", "))
        };
        println!("  {marker} {label:<10} {}{detail}", step.fqn);
    }
    if plan
        .actions
        .iter()
        .all(|step| matches!(step.action, PlanAction::Noop))
    {
        println!("No changes.");
    } else {
        let summary = counts
            .iter()
            .map(|(label, count)| format!("{count} {label}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!("{summary}");
    }
}

fn plan_json(scope: &ScopeArgs, plan: &ExecutionPlan) -> Value {
    let actions: Vec<Value> = plan
        .actions
        .iter()
        .map(|step| {
            let (label, fields) = action_parts(&step.action);
            json!({
                "fqn": step.fqn,
                "type": step.resource_type,
                "action": label,
                "fields": fields,
                "remoteDrifted": step.remote_drifted,
            })
        })
        .collect();
    json!({
        "project": scope.project,
        "stage": scope.stage,
        "actions": actions,
        "noop": plan.is_noop(),
    })
}

fn print_apply_human(scope: &ScopeArgs, report: &ApplyReport) {
    if report.applied.is_empty() {
        println!(
            "Nothing to apply in {}/{} ({} resource file(s) unchanged).",
            scope.project, scope.stage, report.resources_written
        );
        return;
    }
    println!(
        "Applied {} change(s) in {}/{}:",
        report.applied.len(),
        scope.project,
        scope.stage
    );
    for change in &report.applied {
        println!(
            "  ~ {:<10} {} (serial {})",
            change.action, change.fqn, change.serial
        );
    }
}

fn apply_json(scope: &ScopeArgs, report: &ApplyReport) -> Value {
    let applied: Vec<Value> = report
        .applied
        .iter()
        .map(|change| {
            json!({
                "fqn": change.fqn,
                "action": change.action,
                "serial": change.serial,
            })
        })
        .collect();
    json!({
        "project": scope.project,
        "stage": scope.stage,
        "applied": applied,
        "resourcesWritten": report.resources_written,
    })
}

fn destroy_json(scope: &ScopeArgs, report: &DestroyReport) -> Value {
    json!({
        "project": scope.project,
        "stage": scope.stage,
        "destroyed": report.destroyed,
        "recordsRemoved": report.records_removed,
    })
}

fn print_json(value: &Value) {
    match serde_json::to_string_pretty(value) {
        Ok(rendered) => println!("{rendered}"),
        Err(error) => eprintln!("vrealm: could not render json: {error}"),
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
