//! Shared command context, output and errors.

use modrinthctl_api::{Client, Error};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{IsTerminal, Write};
use std::path::Path;

/// Error categories with their documented exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Usage = 2,
    Validation = 3,
    Auth = 4,
    Permission = 5,
    NotFound = 6,
    Conflict = 7,
    RateLimited = 8,
    Network = 9,
    Api = 10,
    Server = 11,
    ConfirmationRequired = 12,
    Io = 13,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Usage => "usage",
            Kind::Validation => "validation",
            Kind::Auth => "auth",
            Kind::Permission => "permission",
            Kind::NotFound => "not_found",
            Kind::Conflict => "conflict",
            Kind::RateLimited => "rate_limited",
            Kind::Network => "network",
            Kind::Api => "api",
            Kind::Server => "server",
            Kind::ConfirmationRequired => "confirmation_required",
            Kind::Io => "io",
        }
    }
}

#[derive(Debug)]
pub struct CliError {
    pub kind: Kind,
    pub message: String,
    pub hint: Option<String>,
    /// Boxed to keep `Result` small.
    pub source: Option<Box<Error>>,
}

pub type Result<T> = std::result::Result<T, CliError>;

impl CliError {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        CliError {
            kind,
            message: message.into(),
            hint: None,
            source: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Kind::Validation, message)
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Puts what was already done in front of the message.
    pub fn context(mut self, context: impl AsRef<str>) -> Self {
        self.message = format!("{}: {}", context.as_ref(), self.message);
        self
    }

    pub fn to_json(&self) -> Value {
        let api = match self.source.as_deref() {
            Some(Error::Api(e)) => Some(e),
            _ => None,
        };
        json!({
            "kind": self.kind.name(),
            "exit_code": self.kind as i32,
            "message": self.message,
            "hint": self.hint,
            "http_status": api.map(|e| e.status),
            "api_error": api.and_then(|e| e.error.clone()),
            "api_description": api.and_then(|e| e.description.clone()),
            "api_details": api.and_then(|e| e.details.clone()),
            "required_scope": match self.source.as_deref() {
                Some(Error::Api(e)) => e.required_scope,
                Some(Error::MissingToken { required_scope }) => *required_scope,
                _ => None,
            },
            "retry_after_seconds": api.and_then(|e| e.retry_after),
            "outcome_unknown": self.source.as_ref().is_some_and(|e| e.outcome_unknown()),
        })
    }
}

impl From<Error> for CliError {
    fn from(error: Error) -> Self {
        let kind = match &error {
            Error::Api(e) => match e.status {
                401 => Kind::Auth,
                403 => Kind::Permission,
                404 => Kind::NotFound,
                409 => Kind::Conflict,
                429 => Kind::RateLimited,
                500.. => Kind::Server,
                _ => Kind::Api,
            },
            Error::Network { .. } => Kind::Network,
            Error::Decode { .. } => Kind::Api,
            Error::InvalidInput(_) | Error::DryRun => Kind::Validation,
            Error::MissingToken { .. } => Kind::Auth,
            Error::Io(_) => Kind::Io,
        };
        let hint = match &error {
            _ if error.outcome_unknown() => Some(
                "The change may have been applied. Check the current state on Modrinth before \
                 trying again."
                    .to_owned(),
            ),
            Error::MissingToken { .. } => {
                Some("Run 'modrinthctl auth login' or set MODRINTH_TOKEN.".to_owned())
            }
            Error::Api(e) if e.status == 429 => e
                .retry_after
                .map(|s| format!("The rate limit resets in {s} seconds.")),
            _ => None,
        };
        CliError {
            kind,
            message: error.to_string(),
            hint,
            source: Some(Box::new(error)),
        }
    }
}

/// Result of a command in all output formats.
pub struct Output {
    pub data: Value,
    pub text: String,
    /// Lines printed with `--quiet`.
    pub quiet: Vec<String>,
}

impl Output {
    pub fn new(data: impl serde::Serialize, text: impl Into<String>) -> Self {
        Output {
            // The types involved contain no maps with non-string keys, so this cannot fail.
            data: serde_json::to_value(data).unwrap_or(Value::Null),
            text: text.into(),
            quiet: Vec::new(),
        }
    }

    pub fn quiet(mut self, lines: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.quiet = lines.into_iter().map(Into::into).collect();
        self
    }

    /// Lists always have the same shape: `{"items": [...], "total": n}`.
    pub fn list(
        items: &[impl serde::Serialize],
        total: u64,
        ids: impl IntoIterator<Item = impl Into<String>>,
        text: String,
    ) -> Self {
        Output::new(json!({"items": items, "total": total}), text).quiet(ids)
    }
}

pub struct Ctx {
    pub client: Client,
    pub api_url: String,
    pub quiet: bool,
    pub dry_run: bool,
    pub yes: bool,
    pub interactive: bool,
    /// Where the token came from: `environment` or `credential_store`.
    pub token_source: Option<&'static str>,
    pub warnings: RefCell<Vec<String>>,
}

impl Ctx {
    pub fn warn(&self, message: impl Into<String>) {
        let message = message.into();
        if !self.quiet {
            eprint_line(&format!("warning: {message}"));
        }
        self.warnings.borrow_mut().push(message);
    }

    /// Asks before a destructive action. Without a terminal, `--yes` is required.
    pub fn confirm(&self, question: &str) -> Result<()> {
        if self.yes || self.dry_run {
            return Ok(());
        }
        if !self.interactive {
            return Err(CliError::new(
                Kind::ConfirmationRequired,
                format!("confirmation required: {}", clean(question)),
            )
            .hint("Pass --yes to confirm."));
        }
        let answer = self.prompt(&format!("{question} [y/N] "))?;
        if matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
            Ok(())
        } else {
            Err(CliError::new(Kind::ConfirmationRequired, "cancelled"))
        }
    }

    pub fn prompt(&self, question: &str) -> Result<String> {
        eprint!("{}", clean(question));
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|e| CliError::new(Kind::Io, format!("cannot read the answer: {e}")))?;
        Ok(answer.trim().to_owned())
    }
}

pub fn is_interactive(no_interactive: bool) -> bool {
    !no_interactive && std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Removes control characters, so text from the API cannot control the terminal.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// Like `println!`, but does not panic when the reader closed the pipe.
pub fn print_line(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

pub fn eprint_line(text: &str) {
    let _ = writeln!(std::io::stderr(), "{}", clean(text));
}

/// Renders aligned columns. Line breaks inside cells become spaces.
pub fn table(headers: &[&str], rows: Vec<Vec<String>>) -> String {
    if rows.is_empty() {
        return "No results.".into();
    }
    let mut lines = vec![headers.iter().map(|h| h.to_string()).collect::<Vec<_>>()];
    lines.extend(rows.into_iter().map(|row| {
        let cells = row.into_iter();
        cells
            .map(|c| c.replace(['\n', '\r', '\t'], " "))
            .collect::<Vec<_>>()
    }));
    let widths: Vec<usize> = (0..headers.len())
        .map(|i| {
            lines
                .iter()
                .map(|l| l[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let render = |line: &Vec<String>| {
        let cells = line.iter().zip(&widths);
        let line: String = cells.map(|(c, w)| format!("{c:<w$}  ")).collect();
        line.trim_end().to_owned()
    };
    lines.iter().map(render).collect::<Vec<_>>().join("\n")
}

/// Renders `Label: value` lines and leaves empty values out.
pub fn fields(items: &[(&str, String)]) -> String {
    let items: Vec<_> = items.iter().filter(|(_, v)| !v.is_empty()).collect();
    let width = items.iter().map(|(k, _)| k.len() + 1).max().unwrap_or(0);
    items
        .iter()
        .map(|(k, v)| format!("{:<width$} {v}", format!("{k}:")))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path)
        .map_err(|e| CliError::new(Kind::Io, format!("cannot read {}: {e}", path.display())))
}

/// Reads UTF-8 text from a file, or from stdin for `-`. A byte order mark is removed.
pub fn read_text(path: &Path) -> Result<String> {
    let bytes = if path == Path::new("-") {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes)
            .map_err(|e| CliError::new(Kind::Io, format!("cannot read stdin: {e}")))?;
        bytes
    } else {
        read_file(path)?
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| CliError::invalid(format!("{} is not UTF-8 text", path.display())))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// Text given directly or through a file option.
pub fn text_or_file(text: Option<String>, file: Option<&Path>) -> Result<Option<String>> {
    match (text, file) {
        (Some(text), _) => Ok(Some(text)),
        (None, Some(path)) => read_text(path).map(Some),
        (None, None) => Ok(None),
    }
}

/// Reads an image and checks the documented type and size limits.
pub fn read_image(path: &Path, max: u64) -> Result<(String, Vec<u8>)> {
    let ext = extension(path);
    if modrinthctl_api::image_content_type(&ext).is_none() {
        return Err(CliError::invalid(format!(
            "{}: unsupported image type; use png, jpg, jpeg, bmp, gif, webp, svg, svgz or rgb",
            path.display()
        )));
    }
    let bytes = read_file(path)?;
    if bytes.is_empty() || bytes.len() as u64 > max {
        return Err(CliError::invalid(format!(
            "{} has {} bytes; images must have between 1 and {max} bytes",
            path.display(),
            bytes.len()
        )));
    }
    Ok((ext, bytes))
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_escapes_are_removed() {
        assert_eq!(clean("a\x1b[31mb\r\n\tc\u{9b}"), "a[31mb\n\tc");
    }

    #[test]
    fn table_aligns_and_flattens() {
        let text = table(
            &["ID", "NAME"],
            vec![
                vec!["abc".into(), "x\ny".into()],
                vec!["d".into(), "".into()],
            ],
        );
        assert_eq!(text, "ID   NAME\nabc  x y\nd");
    }
}
