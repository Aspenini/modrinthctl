mod auth;
mod cli;
mod config;
mod ctx;
mod gallery;
mod misc;
mod project;
mod version;

use clap::{CommandFactory, Parser};
use cli::{Cli, Command, Global};
use ctx::{CliError, Ctx, Kind, Output, eprint_line, print_line};
use modrinthctl_api::{Client, Error, Event, Token};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::process::ExitCode;
use std::time::Duration;

/// Increased when the JSON output changes incompatibly.
const SCHEMA_VERSION: u32 = 1;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return parse_error(&error),
    };
    if let Command::Completions { shell } = cli.command {
        let mut script = Vec::new();
        clap_complete::generate(shell, &mut Cli::command(), "modrinthctl", &mut script);
        print_line(String::from_utf8_lossy(&script).trim_end());
        return ExitCode::SUCCESS;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match runtime {
        Ok(runtime) => runtime.block_on(run(cli)),
        Err(e) => {
            eprint_line(&format!("error: cannot start: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Reports invalid arguments, as JSON too if it was asked for.
fn parse_error(error: &clap::Error) -> ExitCode {
    if error.use_stderr() && std::env::args_os().any(|a| a == "--json") {
        let error = CliError::new(Kind::Usage, error.render().to_string().trim().to_owned());
        return report_error(&error, true, false, &[]);
    }
    let _ = error.print();
    ExitCode::from(error.exit_code() as u8)
}

async fn run(cli: Cli) -> ExitCode {
    let global = cli.global;
    let (json, quiet, dry_run) = (global.json, global.quiet, global.dry_run);
    let ctx = match context(&global) {
        Ok(ctx) => ctx,
        Err(error) => return report_error(&error, json, dry_run, &[]),
    };
    let result = dispatch(&ctx, cli.command, &global).await;
    let planned = ctx.client.planned_requests();
    let result = match result {
        // Commands run normally in a dry run. What they tried to change is the result.
        Ok(_) if !planned.is_empty() => Ok(plan_output(&ctx, &planned)),
        Err(e) if matches!(e.source.as_deref(), Some(Error::DryRun)) => {
            Ok(plan_output(&ctx, &planned))
        }
        other => other,
    };
    match result {
        Ok(output) => {
            if json {
                let warnings = ctx.warnings.borrow();
                print_json(&json!({
                    "schema_version": SCHEMA_VERSION,
                    "ok": true,
                    "dry_run": dry_run,
                    "data": output.data,
                    "warnings": *warnings,
                }));
            } else if quiet {
                for line in &output.quiet {
                    print_line(&ctx::clean(line));
                }
            } else {
                print_line(&ctx::clean(&output.text));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let error = explain_unauthorized(&ctx, error).await;
            report_error(&error, json, dry_run, &ctx.warnings.borrow())
        }
    }
}

fn client(global: &Global, token: Option<Token>) -> ctx::Result<Client> {
    let mut builder = Client::builder(concat!("modrinthctl/", env!("CARGO_PKG_VERSION")))
        .base_url(&global.api_url)
        .token(token)
        .timeout(Duration::from_secs(global.timeout))
        .transfer_timeout(Duration::from_secs(global.transfer_timeout))
        .max_retries(global.retries)
        .dry_run(global.dry_run);
    let (verbose, quiet) = (global.verbose, global.quiet);
    builder = builder.observer(move |event| match event {
        Event::Request { method, url } if verbose => eprint_line(&format!("> {method} {url}")),
        Event::Response {
            status,
            ratelimit_remaining,
        } if verbose => {
            let remaining = ratelimit_remaining
                .map(|r| format!(" (rate limit remaining: {r})"))
                .unwrap_or_default();
            eprint_line(&format!("< HTTP {status}{remaining}"));
        }
        Event::Retry {
            reason,
            wait,
            attempt,
        } if !quiet => eprint_line(&format!(
            "retry {attempt} in {:.1} s: {reason}",
            wait.as_secs_f32()
        )),
        _ => {}
    });
    Ok(builder.build()?)
}

fn context(global: &Global) -> ctx::Result<Ctx> {
    let (token, store_problem) = auth::load_token(&global.api_url);
    if let Some(problem) = store_problem.filter(|_| global.verbose) {
        eprint_line(&format!("system credential store not used: {problem}"));
    }
    let token_source = token.as_ref().map(|(_, source)| *source);
    Ok(Ctx {
        client: client(global, token.map(|(token, _)| token))?,
        api_url: global.api_url.trim_end_matches('/').to_owned(),
        quiet: global.quiet,
        dry_run: global.dry_run,
        yes: global.yes,
        interactive: ctx::is_interactive(global.no_interactive),
        token_source,
        warnings: RefCell::default(),
    })
}

async fn dispatch(ctx: &Ctx, command: Command, global: &Global) -> ctx::Result<Output> {
    match command {
        Command::Auth(c) => auth::run(ctx, c, |token| client(global, Some(token))).await,
        Command::Project(c) => project::run(ctx, c).await,
        Command::Version(c) => version::run(ctx, c).await,
        Command::Gallery(c) => gallery::run(ctx, c).await,
        Command::Team(c) => misc::team(ctx, c).await,
        Command::User(c) => misc::user(ctx, c).await,
        Command::File(c) => misc::file(ctx, c).await,
        Command::Tag(c) => misc::tag(ctx, c).await,
        Command::Init(args) => config::init(ctx, args),
        Command::Validate(args) => config::validate(ctx, args).await,
        Command::Config(c) => config::show(c),
        Command::Completions { .. } => unreachable!("handled in main"),
    }
}

fn plan_output(ctx: &Ctx, planned: &[modrinthctl_api::PlannedRequest]) -> Output {
    if !ctx.client.has_token() {
        ctx.warn("no token is configured; the real command needs one");
    }
    let mut text = String::from("Dry run: nothing was changed. These requests would be sent:");
    for request in planned {
        text += &format!("\n\n{} {}", request.method, request.path);
        for (key, value) in &request.query {
            text += &format!("\n  {key} = {value}");
        }
        if let Some(body) = &request.body {
            text += &format!("\n{body:#}");
        }
        for file in &request.files {
            text += &format!("\n  file {file}");
        }
    }
    Output::new(json!({"requests": planned}), text)
}

/// Modrinth answers 401 both for bad tokens and for missing scopes. Asking for the token's user
/// tells the two apart.
async fn explain_unauthorized(ctx: &Ctx, mut error: CliError) -> CliError {
    let Some(Error::Api(api)) = error.source.as_deref() else {
        return error;
    };
    if api.status != 401 || error.hint.is_some() {
        return error;
    }
    let scope = api.required_scope;
    let asked_for_user = api.path.ends_with("/user");
    error.hint = Some(if !ctx.client.has_token() {
        "Run 'modrinthctl auth login' or set MODRINTH_TOKEN.".into()
    } else if !asked_for_user && ctx.client.current_user().await.is_ok() {
        error.kind = Kind::Permission;
        let scope = scope.map_or(String::new(), |s| format!(" the {s} scope or"));
        format!("The token is valid, but it lacks{scope} permission for this project.")
    } else {
        "The token is invalid, expired or revoked, or it lacks the USER_READ scope. Create a new \
         one at https://modrinth.com/settings/pats."
            .into()
    });
    error
}

fn print_json(value: &Value) {
    print_line(&format!("{value:#}"));
}

fn report_error(error: &CliError, json: bool, dry_run: bool, warnings: &[String]) -> ExitCode {
    eprint_line(&if error.message.starts_with("error:") {
        error.message.clone()
    } else {
        format!("error: {}", error.message)
    });
    if let Some(hint) = &error.hint {
        eprint_line(&format!("hint: {hint}"));
    }
    if json {
        print_json(&json!({
            "schema_version": SCHEMA_VERSION,
            "ok": false,
            "dry_run": dry_run,
            "error": error.to_json(),
            "warnings": warnings,
        }));
    }
    ExitCode::from(error.kind as u8)
}
