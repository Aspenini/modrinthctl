//! `modrinth.toml` and the commands that work on it.

use crate::cli::{ConfigCommand, InitArgs, ValidateArgs};
use crate::ctx::{CliError, Ctx, Kind, Output, Result, fields, read_text};
use crate::version::{self, DependencySpec, PublishSpec};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};

pub const DEFAULT_PATH: &str = "modrinth.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    project: ProjectSection,
    #[serde(default)]
    version: VersionSection,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectSection {
    /// ID or slug.
    #[serde(alias = "id")]
    slug: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct VersionSection {
    name: Option<String>,
    number: Option<String>,
    channel: Option<String>,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    files: Vec<PathBuf>,
    additional_files: Vec<AdditionalFile>,
    primary_file: Option<PathBuf>,
    changelog: Option<String>,
    changelog_file: Option<PathBuf>,
    dependencies: Vec<DependencyEntry>,
    featured: Option<bool>,
    status: Option<String>,
    environment: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdditionalFile {
    path: PathBuf,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DependencyEntry {
    project: String,
    version: Option<String>,
    #[serde(rename = "type", default = "required")]
    kind: String,
}

fn required() -> String {
    "required".into()
}

/// Loads a configuration file. Relative paths are resolved against its directory.
pub fn load(path: &Path) -> Result<PublishSpec> {
    if !path.exists() {
        return Err(CliError::new(
            Kind::Io,
            format!("configuration file {} does not exist", path.display()),
        )
        .hint("Create one with 'modrinthctl init'."));
    }
    let base = path.parent().unwrap_or(Path::new(""));
    parse(&read_text(path)?, base)
        .map_err(|message| CliError::invalid(format!("{}: {message}", path.display())))
}

fn parse(text: &str, base: &Path) -> std::result::Result<PublishSpec, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let v = file.version;
    if v.changelog.is_some() && v.changelog_file.is_some() {
        return Err("set either version.changelog or version.changelog_file, not both".into());
    }
    let resolve = |p: PathBuf| base.join(p);
    Ok(PublishSpec {
        project: Some(file.project.slug),
        name: v.name,
        number: v.number,
        channel: v.channel,
        game_versions: v.game_versions,
        loaders: v.loaders,
        files: v.files.into_iter().map(resolve).collect(),
        additional_files: v
            .additional_files
            .into_iter()
            .map(|f| (f.kind, resolve(f.path)))
            .collect(),
        primary_file: v.primary_file.map(resolve),
        changelog: v.changelog,
        changelog_file: v.changelog_file.map(resolve),
        dependencies: v
            .dependencies
            .into_iter()
            .map(|d| DependencySpec {
                project: d.project,
                version: d.version,
                kind: d.kind,
            })
            .collect(),
        featured: v.featured,
        status: v.status,
        environment: v.environment,
    })
}

pub fn init(ctx: &Ctx, args: InitArgs) -> Result<Output> {
    let path = &args.config;
    if path.exists() && !args.force {
        return Err(
            CliError::new(Kind::Conflict, format!("{} already exists", path.display()))
                .hint("Pass --force to overwrite it."),
        );
    }
    let project = match args.project {
        Some(project) => project,
        None => {
            let directory = std::env::current_dir()
                .ok()
                .and_then(|d| Some(d.file_name()?.to_string_lossy().to_lowercase()))
                .unwrap_or_else(|| "my-project".into())
                .replace(' ', "-");
            if ctx.interactive {
                let answer = ctx.prompt(&format!("Project ID or slug [{directory}]: "))?;
                if answer.is_empty() { directory } else { answer }
            } else {
                ctx.warn(format!(
                    "using the directory name '{directory}' as the project; pass --project to change it"
                ));
                directory
            }
        }
    };
    let or = |values: Vec<String>, default: &str| {
        if values.is_empty() {
            vec![default.to_owned()]
        } else {
            values
        }
    };
    // Serializing through toml::Value takes care of quoting.
    let q = |value: &str| toml::Value::from(value).to_string();
    let list = |values: &[String]| {
        let values: Vec<_> = values.iter().map(|v| q(v)).collect();
        format!("[{}]", values.join(", "))
    };
    let text = format!(
        "# Configuration for modrinthctl. Paths are relative to this file.\n\
         # Publish with: modrinthctl version publish --config {config}\n\
         \n\
         [project]\n\
         slug = {project}\n\
         \n\
         [version]\n\
         name = {number}\n\
         number = {number}\n\
         channel = {channel}\n\
         # Accepted values: modrinthctl tag game-versions, modrinthctl tag loaders\n\
         game_versions = {game_versions}\n\
         loaders = {loaders}\n\
         files = {files}\n\
         # changelog_file = \"CHANGELOG.md\"\n\
         # environment = \"client_and_server\"\n\
         # featured = false\n\
         \n\
         # [[version.dependencies]]\n\
         # project = \"fabric-api\"\n\
         # type = \"required\"\n",
        config = path.display(),
        project = q(&project),
        number = q(&args.number),
        channel = q(&args.channel),
        game_versions = list(&or(args.game_versions, "1.21.1")),
        loaders = list(&or(args.loaders, "fabric")),
        files = list(&or(args.files, "build/libs/my-project-1.0.0.jar")),
    );
    if !ctx.dry_run {
        std::fs::write(path, &text).map_err(|e| {
            CliError::new(Kind::Io, format!("cannot write {}: {e}", path.display()))
        })?;
    }
    let verb = if ctx.dry_run {
        "Would create"
    } else {
        "Created"
    };
    Ok(Output::new(
        json!({"path": path, "written": !ctx.dry_run, "content": text}),
        format!(
            "{verb} {}. Review it, then run 'modrinthctl validate'.",
            path.display()
        ),
    )
    .quiet([path.display().to_string()]))
}

pub async fn validate(ctx: &Ctx, args: ValidateArgs) -> Result<Output> {
    let spec = load(&args.config)?;
    let mut problems = version::check_local(&spec);
    if !args.offline {
        version::check_remote(ctx, &spec, &mut problems).await?;
        if let Some(project) = &spec.project {
            match ctx.client.project_id(project).await {
                Ok(_) => {}
                Err(e) if e.status() == Some(404) => problems.error(format!(
                    "project '{project}' was not found, or is not visible to {}",
                    if ctx.client.has_token() {
                        "this token"
                    } else {
                        "you without a token"
                    }
                )),
                Err(e) => return Err(e.into()),
            }
        }
    }
    problems.finish(ctx)?;
    Ok(Output::new(
        json!({"valid": true, "config": args.config, "offline": args.offline}),
        format!("{} is valid.", args.config.display()),
    ))
}

pub fn show(command: ConfigCommand) -> Result<Output> {
    let ConfigCommand::Show { config } = command;
    let spec = load(&config)?;
    let paths = |files: &[PathBuf]| {
        let files: Vec<_> = files.iter().map(|f| f.display().to_string()).collect();
        files.join(", ")
    };
    let text = fields(&[
        ("Config", config.display().to_string()),
        ("Project", spec.project.clone().unwrap_or_default()),
        ("Name", spec.name().unwrap_or_default().to_owned()),
        ("Number", spec.number.clone().unwrap_or_default()),
        ("Channel", spec.channel().to_owned()),
        ("Game versions", spec.game_versions.join(", ")),
        ("Loaders", spec.loaders.join(", ")),
        ("Files", paths(&spec.files)),
        (
            "Additional files",
            spec.additional_files
                .iter()
                .map(|(kind, path)| format!("{kind}={}", path.display()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        (
            "Changelog",
            match (&spec.changelog_file, &spec.changelog) {
                (Some(path), _) => path.display().to_string(),
                (None, Some(_)) => "inline".into(),
                _ => String::new(),
            },
        ),
        (
            "Dependencies",
            spec.dependencies
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ("Featured", spec.featured().to_string()),
        ("Status", spec.status.clone().unwrap_or_default()),
        ("Environment", spec.environment.clone().unwrap_or_default()),
    ]);
    Ok(Output::new(
        json!({
            "config": config,
            "project": spec.project,
            "version": {
                "name": spec.name(),
                "number": spec.number,
                "channel": spec.channel(),
                "game_versions": spec.game_versions,
                "loaders": spec.loaders,
                "files": spec.files,
                "additional_files": spec.additional_files.iter()
                    .map(|(kind, path)| json!({"type": kind, "path": path})).collect::<Vec<_>>(),
                "primary_file": spec.primary_file,
                "changelog": spec.changelog,
                "changelog_file": spec.changelog_file,
                "dependencies": spec.dependencies.iter()
                    .map(|d| json!({"project": d.project, "version": d.version, "type": d.kind}))
                    .collect::<Vec<_>>(),
                "featured": spec.featured(),
                "status": spec.status,
                "environment": spec.environment,
            }
        }),
        text,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_config() {
        let spec = parse(
            r#"
            [project]
            slug = "kevincraft"
            [version]
            number = "1.1.0"
            files = ["dist/a.zip"]
            additional_files = [{ path = "dist/s.jar", type = "sources-jar" }]
            changelog_file = "CHANGELOG.md"
            [[version.dependencies]]
            project = "fabric-api"
            "#,
            Path::new("repo"),
        )
        .unwrap();
        assert_eq!(spec.name(), Some("1.1.0"));
        assert_eq!(spec.channel(), "release");
        assert_eq!(spec.files, [Path::new("repo").join("dist/a.zip")]);
        assert_eq!(spec.additional_files[0].0, "sources-jar");
        assert_eq!(spec.dependencies[0].kind, "required");
    }

    #[test]
    fn rejects_unknown_keys_and_conflicts() {
        let base = Path::new("");
        assert!(parse("[project]\nslug='a'\n[version]\nloader=['x']", base).is_err());
        assert!(parse("[version]\nnumber='1'", base).is_err());
        let both = "[project]\nslug='a'\n[version]\nchangelog='x'\nchangelog_file='y'";
        assert!(parse(both, base).unwrap_err().contains("not both"));
    }
}
