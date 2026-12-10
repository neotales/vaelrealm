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
use vrealm_core::{ExecutionMode, NoopTelemetrySink, OnDrift, PlanAction, TelemetrySink};
use vrealm_js::{ApplyReport, DestroyReport, EngineConfig, ExecutionPlan, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, ResourceIndex, ScopeDek, StateBackend};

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
    /// Create the identity, scope key, and starter module.
    Init(InitArgs),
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
    #[command(flatten)]
    scope: ScopeArgs,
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
    match runtime.block_on(run(cli)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("vrealm: {error}");
            ExitCode::from(1)
        }
    }
}

async fn run(cli: Cli) -> Result<ExitCode> {
    match cli.command {
        Command::Init(args) => init(&cli.identity, args),
        Command::Plan(args) => plan(&cli.identity, args).await,
        Command::Apply(args) => apply(&cli.identity, args).await,
        Command::Drift(args) => drift(&cli.identity, args).await,
        Command::Destroy(args) => destroy(&cli.identity, args).await,
        Command::State(args) => state(args),
        Command::ForceUnlock(args) => force_unlock(args),
    }
}

fn init(identity_override: &Option<PathBuf>, args: InitArgs) -> Result<ExitCode> {
    fs::create_dir_all(&args.dir)?;
    ensure_private_gitignore(&args.dir)?;
    let custom_identity = custom_identity_path(identity_override);
    let identity_path = custom_identity
        .clone()
        .unwrap_or_else(|| args.dir.join(DEFAULT_IDENTITY));
    let party = if identity_path.exists() {
        AgeParty::from_private_key(&read_private_key(&identity_path)?)?
    } else {
        if custom_identity.is_some() {
            return Err(io::Error::other(
                "custom identity file must already exist; refusing to generate a private key at an unverified custom path. Omit --identity and VREALM_AGE_IDENTITY to generate the protected default",
            ).into());
        }
        let (party, private_key) = AgeParty::generate_with_private_key()?;
        write_identity_file(&identity_path, &party, &private_key)?;
        party
    };

    let backend = LocalFsBackend::new(&args.dir);
    let project = args.scope.project.as_str();
    let stage = args.scope.stage.as_str();
    if backend.read_scope_key(project, stage)?.is_none() {
        let dek = ScopeDek::generate()?;
        let wrapped = dek.wrap_for(&[&party])?;
        backend.write_scope_key(project, stage, &wrapped)?;
        backend.write_scope_meta(
            project,
            stage,
            &json!({ "kid": format!("dek-{}", now_unix()) }),
        )?;
    } else if backend.read_scope_meta(project, stage)?.is_none() {
        backend.write_scope_meta(
            project,
            stage,
            &json!({ "kid": format!("dek-{}", now_unix()) }),
        )?;
    }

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
    println!("  identity  {}", identity_path.display());
    println!("  scope     state/{project}/{stage}/scope.key.age");
    println!("  entry     {}", entry.display());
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

async fn plan(identity_override: &Option<PathBuf>, args: PlanArgs) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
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

async fn apply(identity_override: &Option<PathBuf>, args: ApplyArgs) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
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

async fn drift(identity_override: &Option<PathBuf>, args: DriftArgs) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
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

async fn destroy(identity_override: &Option<PathBuf>, args: DestroyArgs) -> Result<ExitCode> {
    let mut engine = load_engine(
        identity_override,
        &args.scope,
        args.file.as_deref().unwrap_or(Path::new(DEFAULT_ENTRY)),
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

fn resolve_identity_path(identity_override: &Option<PathBuf>, cwd: &Path) -> PathBuf {
    custom_identity_path(identity_override).unwrap_or_else(|| cwd.join(DEFAULT_IDENTITY))
}

fn custom_identity_path(identity_override: &Option<PathBuf>) -> Option<PathBuf> {
    if let Some(path) = identity_override {
        return Some(path.clone());
    }
    if let Some(value) = std::env::var_os("VREALM_AGE_IDENTITY")
        && !value.is_empty()
    {
        return Some(PathBuf::from(value));
    }
    None
}

fn read_private_key(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("could not read identity file {}: {error}", path.display()),
        )
    })?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        return Ok(line.to_owned());
    }
    Err(io::Error::other(format!(
        "identity file {} has no private key",
        path.display()
    ))
    .into())
}

fn write_identity_file(path: &Path, party: &AgeParty, private_key: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let public_key = party.public_key()?;
    let body = format!("# vrealm identity\n# public key: {public_key}\n{private_key}\n");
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

fn build_engine(identity_override: &Option<PathBuf>, scope: &ScopeArgs) -> Result<VrealmEngine> {
    let root = std::env::current_dir()?;
    let identity_path = resolve_identity_path(identity_override, &root);
    let private_key = read_private_key(&identity_path)?;
    let party = AgeParty::from_private_key(&private_key)?;
    let sink: Arc<dyn TelemetrySink> = Arc::new(NoopTelemetrySink);
    let config = EngineConfig {
        project: scope.project.clone(),
        stage: scope.stage.clone(),
        state_root: root,
        age_party: party,
        telemetry_sink: sink,
    };
    Ok(VrealmEngine::new(config)?)
}

async fn load_engine(
    identity_override: &Option<PathBuf>,
    scope: &ScopeArgs,
    entry: &Path,
) -> Result<VrealmEngine> {
    let mut engine = build_engine(identity_override, scope)?;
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
