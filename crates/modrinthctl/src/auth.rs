use crate::cli::AuthCommand;
use crate::ctx::{CliError, Ctx, Kind, Output, Result};
use modrinthctl_api::{Error, Token, User};
use serde_json::json;
use std::io::Read;

const SERVICE: &str = "modrinthctl";
/// Set to a non-empty value to never touch the system credential store.
const NO_KEYRING: &str = "MODRINTHCTL_NO_KEYRING";

/// Runs `action` on the stored credential. Tokens are stored per API URL, so a production token is
/// never sent to another server. Some stores block on their own runtime, hence the thread.
fn with_entry<T: Send + 'static>(
    api_url: &str,
    action: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> std::result::Result<Option<T>, String> {
    if std::env::var_os(NO_KEYRING).is_some_and(|v| !v.is_empty()) {
        return Err(format!("disabled by {NO_KEYRING}"));
    }
    let account = api_url.trim_end_matches('/').to_owned();
    let result =
        std::thread::spawn(move || keyring::Entry::new(SERVICE, &account).and_then(action)).join();
    match result {
        Ok(Ok(value)) => Ok(Some(value)),
        Ok(Err(keyring::Error::NoEntry)) => Ok(None),
        // Some variants of this error contain the credential, so only its kind is reported.
        Ok(Err(keyring::Error::BadEncoding(_))) => Err("the stored token is not valid text".into()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the credential store failed unexpectedly".into()),
    }
}

/// Finds the token to use. A missing credential store only yields a message, because public data
/// can be read without a token.
pub fn load_token(api_url: &str) -> (Option<(Token, &'static str)>, Option<String>) {
    let from_env = std::env::var("MODRINTH_TOKEN").ok();
    if let Some(token) = from_env.as_deref().and_then(Token::new) {
        return (Some((token, "environment")), None);
    }
    match with_entry(api_url, |entry| entry.get_password()) {
        Ok(token) => (
            token
                .as_deref()
                .and_then(Token::new)
                .map(|t| (t, "credential_store")),
            None,
        ),
        Err(message) => (None, Some(message)),
    }
}

fn store_error(message: String) -> CliError {
    CliError::new(
        Kind::Io,
        format!("cannot use the system credential store: {message}"),
    )
    .hint("Set the MODRINTH_TOKEN environment variable instead. Tokens are never saved in files.")
}

fn user_json(user: &User) -> serde_json::Value {
    json!({"id": user.id, "username": user.username})
}

pub async fn run(
    ctx: &Ctx,
    command: AuthCommand,
    client_with: impl Fn(Token) -> Result<modrinthctl_api::Client>,
) -> Result<Output> {
    match command {
        AuthCommand::Login {
            with_token,
            no_verify,
        } => {
            let input = if with_token {
                let mut input = String::new();
                std::io::stdin()
                    .read_to_string(&mut input)
                    .map_err(|e| CliError::new(Kind::Io, format!("cannot read stdin: {e}")))?;
                input
            } else if ctx.interactive {
                eprintln!("Create a token at https://modrinth.com/settings/pats");
                rpassword::prompt_password("Token (input is hidden): ")
                    .map_err(|e| CliError::new(Kind::Io, format!("cannot read the token: {e}")))?
            } else {
                return Err(CliError::new(
                    Kind::Usage,
                    "cannot prompt for the token without a terminal",
                )
                .hint("Pipe it to 'modrinthctl auth login --with-token' or set MODRINTH_TOKEN."));
            };
            let input = input.trim_start_matches('\u{feff}');
            let token = Token::new(input).ok_or_else(|| CliError::invalid("the token is empty"))?;
            let user = if no_verify {
                None
            } else {
                let user = client_with(token.clone())?.current_user().await;
                Some(user.map_err(|e| {
                    let unauthorized = e.status() == Some(401);
                    let error = CliError::from(e).context("the token was not saved");
                    if unauthorized {
                        error.hint(
                            "The token is invalid, expired or lacks the USER_READ scope. Use \
                             --no-verify to save a token without that scope.",
                        )
                    } else {
                        error
                    }
                })?)
            };
            if !ctx.dry_run {
                let value = token.expose().to_owned();
                with_entry(&ctx.api_url, move |entry| entry.set_password(&value))
                    .map_err(store_error)?;
            }
            if ctx.token_source == Some("environment") {
                ctx.warn("MODRINTH_TOKEN is set and takes precedence over the saved token");
            }
            let verb = if ctx.dry_run { "Would save" } else { "Saved" };
            let text = match &user {
                Some(user) => format!("{verb} the token of {}.", user.username),
                None => format!("{verb} the token without checking it."),
            };
            Ok(Output::new(
                json!({"saved": !ctx.dry_run, "verified": user.is_some(), "user": user.as_ref().map(user_json)}),
                text,
            ))
        }
        AuthCommand::Logout => {
            let removed = if ctx.dry_run {
                with_entry(&ctx.api_url, |entry| entry.get_password())
                    .map_err(store_error)?
                    .is_some()
            } else {
                with_entry(&ctx.api_url, |entry| entry.delete_credential())
                    .map_err(store_error)?
                    .is_some()
            };
            if ctx.token_source == Some("environment") {
                ctx.warn("MODRINTH_TOKEN is still set and will be used");
            }
            let text = match (removed, ctx.dry_run) {
                (true, false) => {
                    "Removed the saved token. It stays valid until you revoke it on Modrinth."
                }
                (true, true) => "Would remove the saved token.",
                (false, _) => "No token was saved.",
            };
            Ok(Output::new(
                json!({"removed": removed && !ctx.dry_run}),
                text,
            ))
        }
        AuthCommand::Status => {
            let Some(source) = ctx.token_source else {
                let mut error = CliError::from(Error::MissingToken {
                    required_scope: None,
                });
                error.message = format!("no token is configured for {}", ctx.api_url);
                return Err(error);
            };
            let user = ctx.client.current_user().await?;
            Ok(Output::new(
                json!({
                    "authenticated": true,
                    "source": source,
                    "api_url": ctx.api_url,
                    "user": user_json(&user),
                }),
                format!(
                    "Logged in to {} as {} (token from {}).",
                    ctx.api_url,
                    user.username,
                    source.replace('_', " ")
                ),
            )
            .quiet([user.username]))
        }
    }
}
