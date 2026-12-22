use crate::cli::*;
use crate::config;
use crate::ctx::*;
use modrinthctl_api::{
    Dependency, FilePart, FileTypeEdit, Version, VersionCreate, VersionEdit, VersionFile,
    VersionFilter,
};
use serde_json::json;
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// File extensions the API documents for version files.
const FILE_EXTENSIONS: &[&str] = &["jar", "zip", "mrpack", "litemod"];
/// Extensions for files of the documented type `signature`.
const SIGNATURE_EXTENSIONS: &[&str] = &["asc", "gpg", "sig"];

pub async fn run(ctx: &Ctx, command: VersionCommand) -> Result<Output> {
    match command {
        VersionCommand::List {
            project,
            loaders,
            game_versions,
            channel,
            featured,
            changelogs,
            limit,
            offset,
        } => {
            let filter = VersionFilter {
                loaders,
                game_versions,
                featured,
                include_changelog: changelogs,
            };
            let mut versions = ctx.client.list_versions(&project, &filter).await?;
            // The documented endpoint has no channel filter or paging, so both happen here.
            if let Some(channel) = channel {
                versions.retain(|v| v.version_type == channel);
            }
            let total = versions.len() as u64;
            let limit = limit.unwrap_or(usize::MAX);
            let versions: Vec<_> = versions.into_iter().skip(offset).take(limit).collect();
            Ok(version_list(&versions, total))
        }
        VersionCommand::Get { version } => Ok(version_output(&find(ctx, &version).await?)),
        VersionCommand::Publish(args) => publish(ctx, *args).await,
        VersionCommand::Edit(args) => edit(ctx, *args).await,
        VersionCommand::Delete { version } => {
            let version = find(ctx, &version).await?;
            ctx.confirm(&format!(
                "Permanently delete version '{}' ({}, {})?",
                version.name, version.version_number, version.id
            ))?;
            ctx.client.delete_version(&version.id).await?;
            Ok(Output::new(
                json!({"deleted": true, "id": version.id, "version_number": version.version_number}),
                format!("Deleted version {}.", version.name),
            ))
        }
        VersionCommand::Download {
            version,
            output,
            file,
            all,
            force,
        } => download(ctx, &find(ctx, &version).await?, &output, &file, all, force).await,
        VersionCommand::Schedule {
            version,
            time,
            status,
        } => {
            let version = find(ctx, &version).await?;
            ctx.client
                .schedule_version(&version.id, &time, &status)
                .await?;
            Ok(Output::new(
                json!({"id": version.id, "time": time, "requested_status": status}),
                format!("Scheduled {} for {time}.", version.name),
            ))
        }
    }
}

async fn find(ctx: &Ctx, version: &VersionRef) -> Result<Version> {
    match &version.project {
        Some(project) => Ok(ctx
            .client
            .get_project_version(project, &version.version)
            .await?),
        None => ctx.client.get_version(&version.version).await.map_err(|e| {
            let not_found = e.status() == Some(404);
            let error = CliError::from(e);
            if not_found {
                error.hint("To use a version number instead of an ID, add --project.")
            } else {
                error
            }
        }),
    }
}

pub fn version_list(versions: &[Version], total: u64) -> Output {
    let rows = versions
        .iter()
        .map(|v| {
            vec![
                v.id.clone(),
                v.version_number.clone(),
                v.version_type.clone(),
                v.loaders.join(","),
                match &v.game_versions[..] {
                    [first, .., last] => format!("{first} - {last}"),
                    one => one.join(""),
                },
                v.date_published.chars().take(10).collect(),
                v.name.clone(),
            ]
        })
        .collect();
    let headers = [
        "ID",
        "NUMBER",
        "CHANNEL",
        "LOADERS",
        "GAME VERSIONS",
        "PUBLISHED",
        "NAME",
    ];
    Output::list(
        versions,
        total,
        versions.iter().map(|v| v.id.as_str()),
        table(&headers, rows),
    )
}

fn version_output(v: &Version) -> Output {
    let mut text = fields(&[
        ("Name", v.name.clone()),
        ("ID", v.id.clone()),
        ("Project ID", v.project_id.clone()),
        ("Number", v.version_number.clone()),
        ("Channel", v.version_type.clone()),
        ("Status", v.status.clone().unwrap_or_default()),
        ("Featured", v.featured.to_string()),
        ("Loaders", v.loaders.join(", ")),
        ("Game versions", v.game_versions.join(", ")),
        ("Environment", v.environment.clone().unwrap_or_default()),
        ("Published", v.date_published.clone()),
        ("Downloads", v.downloads.to_string()),
        (
            "Dependencies",
            v.dependencies
                .iter()
                .map(|d| {
                    let target = d.project_id.as_ref().or(d.file_name.as_ref());
                    let mut text = format!(
                        "{}:{}",
                        d.dependency_type,
                        target.map(String::as_str).unwrap_or("")
                    );
                    if let Some(version) = &d.version_id {
                        text += &format!("@{version}");
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join(", "),
        ),
    ]);
    for file in &v.files {
        let primary = if file.primary { ", primary" } else { "" };
        let kind = file.file_type.as_ref().map(|t| format!(", {t}"));
        text += &format!(
            "\nFile: {} ({} bytes{primary}{})\n  sha512 {}",
            file.filename,
            file.size,
            kind.unwrap_or_default(),
            file.hashes.sha512
        );
    }
    if let Some(changelog) = v.changelog.as_ref().filter(|c| !c.is_empty()) {
        text += &format!("\n\n{changelog}");
    }
    Output::new(v, text).quiet([&*v.id])
}

/// A dependency as the user writes it, before IDs are resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct DependencySpec {
    pub project: String,
    /// Version ID or number.
    pub version: Option<String>,
    pub kind: String,
}

impl fmt::Display for DependencySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.project)?;
        match &self.version {
            Some(version) => write!(f, "@{version}"),
            None => Ok(()),
        }
    }
}

/// Parses `[TYPE:]PROJECT[@VERSION]`.
fn parse_dependency(spec: &str) -> Result<DependencySpec> {
    let (kind, rest) = spec.split_once(':').unwrap_or(("required", spec));
    let (project, version) = match rest.split_once('@') {
        Some((project, version)) => (project, Some(version)),
        None => (rest, None),
    };
    if project.is_empty() || version == Some("") {
        return Err(CliError::invalid(format!(
            "dependency '{spec}' must have the form [TYPE:]PROJECT[@VERSION]"
        )));
    }
    Ok(DependencySpec {
        project: project.into(),
        version: version.map(Into::into),
        kind: kind.into(),
    })
}

/// Everything needed to publish, from the configuration file and the command line.
#[derive(Debug, Clone, Default)]
pub struct PublishSpec {
    pub project: Option<String>,
    pub name: Option<String>,
    pub number: Option<String>,
    pub channel: Option<String>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<PathBuf>,
    /// Pairs of file type and path.
    pub additional_files: Vec<(String, PathBuf)>,
    pub primary_file: Option<PathBuf>,
    pub changelog: Option<String>,
    pub changelog_file: Option<PathBuf>,
    pub dependencies: Vec<DependencySpec>,
    pub featured: Option<bool>,
    pub status: Option<String>,
    pub environment: Option<String>,
}

impl PublishSpec {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref().or(self.number.as_deref())
    }

    pub fn channel(&self) -> &str {
        self.channel.as_deref().unwrap_or("release")
    }

    pub fn featured(&self) -> bool {
        self.featured.unwrap_or(false)
    }

    /// Applies command-line options. A given list replaces the configured one.
    fn overlay(&mut self, args: PublishArgs) -> Result<()> {
        fn set<T>(target: &mut Option<T>, value: Option<T>) {
            if value.is_some() {
                *target = value;
            }
        }
        fn set_list<T>(target: &mut Vec<T>, value: Vec<T>) {
            if !value.is_empty() {
                *target = value;
            }
        }
        set(&mut self.project, args.project);
        set(&mut self.name, args.name);
        set(&mut self.number, args.number);
        set(&mut self.channel, args.channel);
        set(&mut self.featured, args.featured);
        set(&mut self.status, args.status);
        set(&mut self.environment, args.environment);
        set_list(&mut self.game_versions, args.game_versions);
        set_list(&mut self.loaders, args.loaders);
        if !args.files.is_empty() {
            self.files = args.files;
            // A configured primary file refers to the configured files.
            self.primary_file = None;
        }
        set(&mut self.primary_file, args.primary_file);
        let additional = args.additional_files.iter().map(|spec| {
            let (kind, path) = spec.split_once('=').ok_or_else(|| {
                CliError::invalid(format!(
                    "--additional-file '{spec}' must have the form TYPE=PATH"
                ))
            })?;
            Ok((kind.to_owned(), PathBuf::from(path)))
        });
        set_list(
            &mut self.additional_files,
            additional.collect::<Result<_>>()?,
        );
        let dependencies = args.dependencies.iter().map(|d| parse_dependency(d));
        set_list(&mut self.dependencies, dependencies.collect::<Result<_>>()?);
        if args.changelog.is_some() || args.changelog_file.is_some() {
            self.changelog = args.changelog;
            self.changelog_file = args.changelog_file;
        }
        Ok(())
    }

    /// Index of the primary file: the chosen one, or the first.
    fn primary_index(&self) -> Option<usize> {
        let Some(primary) = &self.primary_file else {
            return Some(0);
        };
        let by_path = self.files.iter().position(|f| f == primary);
        by_path.or_else(|| {
            let name = primary.file_name()?;
            self.files.iter().position(|f| f.file_name() == Some(name))
        })
    }
}

/// Collects all problems, so users can fix them in one go.
#[derive(Default)]
pub struct Problems {
    errors: Vec<String>,
    warnings: Vec<String>,
}

impl Problems {
    pub fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    fn one_of(&mut self, field: &str, value: &str, accepted: &[&str]) {
        if !accepted.contains(&value) {
            self.error(format!(
                "invalid {field} '{value}'; accepted: {}",
                accepted.join(", ")
            ));
        }
    }

    pub fn finish(self, ctx: &Ctx) -> Result<()> {
        for warning in self.warnings {
            ctx.warn(warning);
        }
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(CliError::invalid(self.errors.join("\n")))
        }
    }
}

/// Checks that need no network access.
pub fn check_local(spec: &PublishSpec) -> Problems {
    let mut problems = Problems::default();
    match spec.number.as_deref() {
        None | Some("") => problems.error("a version number is required"),
        // These limits come from Modrinth's source code, not from its documentation.
        Some(number) if number.chars().count() > 32 => {
            problems.warn("Modrinth may reject version numbers longer than 32 characters")
        }
        _ => {}
    }
    if spec.name().is_some_and(|n| n.chars().count() > 64) {
        problems.warn("Modrinth may reject version names longer than 64 characters");
    }
    if spec.game_versions.is_empty() {
        problems.error("at least one game version is required");
    }
    if spec.loaders.is_empty() {
        problems.error("at least one loader is required");
    }
    problems.one_of("channel", spec.channel(), CHANNELS);
    if let Some(status) = &spec.status {
        problems.one_of("status", status, VERSION_STATUSES);
    }
    if let Some(environment) = &spec.environment {
        problems.one_of("environment", environment, ENVIRONMENTS);
    }
    for dependency in &spec.dependencies {
        problems.one_of("dependency type", &dependency.kind, DEPENDENCY_TYPES);
    }

    if spec.files.is_empty() && !(spec.status.as_deref() == Some("draft")) {
        problems.error("at least one file is required unless the status is 'draft'");
    }
    if !spec.files.is_empty() && spec.primary_index().is_none() {
        problems.error("the primary file is not one of the files to upload");
    }
    let mut names = HashSet::new();
    let plain = spec.files.iter().map(|f| (None, f));
    let typed = spec.additional_files.iter().map(|(k, f)| (Some(k), f));
    for (kind, path) in plain.chain(typed) {
        if let Some(kind) = kind {
            problems.one_of("file type", kind, FILE_TYPES);
        }
        let signature = kind.is_some_and(|k| k == "signature");
        check_file(path, signature, &mut problems);
        if !names.insert(file_name(path)) {
            problems.error(format!("two files are named '{}'", file_name(path)));
        }
    }
    if let Some(path) = &spec.changelog_file
        && path != Path::new("-")
        && !path.is_file()
    {
        problems.error(format!("changelog file {} does not exist", path.display()));
    }
    problems
}

fn check_file(path: &Path, signature: bool, problems: &mut Problems) {
    let accepted = if signature {
        SIGNATURE_EXTENSIONS
    } else {
        FILE_EXTENSIONS
    };
    if !accepted.contains(&&*extension(path)) {
        problems.error(format!(
            "{}: unsupported file type; accepted: {}",
            path.display(),
            accepted.join(", ")
        ));
    }
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => {
            problems.error(format!("{} is not a file", path.display()));
        }
        Ok(meta) if meta.len() == 0 => problems.error(format!("{} is empty", path.display())),
        Ok(_) => {}
        Err(e) => problems.error(format!("cannot read {}: {e}", path.display())),
    }
}

/// Checks loaders and game versions against the values the API currently accepts.
pub async fn check_remote(ctx: &Ctx, spec: &PublishSpec, problems: &mut Problems) -> Result<()> {
    if !spec.loaders.is_empty() {
        let known = ctx.client.loaders().await?;
        for loader in &spec.loaders {
            if !known.iter().any(|k| k.name == *loader) {
                let names: Vec<_> = known.iter().map(|k| k.name.as_str()).collect();
                problems.error(format!(
                    "unknown loader '{loader}'; accepted: {}",
                    names.join(", ")
                ));
            }
        }
    }
    if !spec.game_versions.is_empty() {
        let known = ctx.client.game_versions().await?;
        for version in &spec.game_versions {
            if !known.iter().any(|k| k.version == *version) {
                problems.error(format!(
                    "unknown game version '{version}'; list accepted values with 'modrinthctl tag \
                     game-versions'"
                ));
            }
        }
    }
    Ok(())
}

async fn resolve_dependencies(ctx: &Ctx, specs: &[DependencySpec]) -> Result<Vec<Dependency>> {
    let mut resolved = Vec::new();
    for spec in specs {
        let context = |e| CliError::from(e).context(format!("dependency '{spec}'"));
        let (project_id, version_id) = match &spec.version {
            Some(version) => {
                let version = ctx.client.get_project_version(&spec.project, version).await;
                let version = version.map_err(context)?;
                (version.project_id, Some(version.id))
            }
            None => {
                let id = ctx.client.project_id(&spec.project).await;
                (id.map_err(context)?, None)
            }
        };
        resolved.push(Dependency {
            project_id: Some(project_id),
            version_id,
            file_name: None,
            dependency_type: spec.kind.clone(),
        });
    }
    Ok(resolved)
}

fn file_part(path: &Path) -> Result<FilePart> {
    Ok(FilePart {
        file_name: file_name(path),
        bytes: read_file(path)?,
    })
}

async fn publish(ctx: &Ctx, args: PublishArgs) -> Result<Output> {
    let allow_duplicate = args.allow_duplicate;
    let mut spec = match (&args.config, &args.project) {
        (Some(path), _) => config::load(path)?,
        (None, None) if Path::new(config::DEFAULT_PATH).exists() => {
            config::load(Path::new(config::DEFAULT_PATH))?
        }
        _ => PublishSpec::default(),
    };
    spec.overlay(args)?;
    let Some(project) = spec.project.clone() else {
        return Err(CliError::new(Kind::Usage, "no project given").hint(
            "Pass a project ID or slug, or create a modrinth.toml with 'modrinthctl init'.",
        ));
    };

    let mut problems = check_local(&spec);
    check_remote(ctx, &spec, &mut problems).await?;
    problems.finish(ctx)?;
    let changelog = text_or_file(spec.changelog.clone(), spec.changelog_file.as_deref())?;
    let dependencies = resolve_dependencies(ctx, &spec.dependencies).await?;
    let number = spec.number.clone().unwrap_or_default();

    // Drafts are invisible without a token. A dry run, for example for a pull request from a fork,
    // should still work then.
    let project_id = match ctx.client.project_id(&project).await {
        Ok(id) => Some(id),
        Err(e) if e.status() == Some(404) && ctx.dry_run && !ctx.client.has_token() => {
            ctx.warn(format!(
                "project '{project}' is not visible without a token, so it was not checked"
            ));
            None
        }
        Err(e) => return Err(CliError::from(e).context(format!("project '{project}'"))),
    };
    if let Some(id) = &project_id
        && !allow_duplicate
    {
        // Modrinth accepts duplicates. Without this check, running a job twice publishes twice.
        let existing = ctx
            .client
            .list_versions(id, &VersionFilter::default())
            .await?;
        let overlaps = |a: &[String], b: &[String]| a.iter().any(|x| b.contains(x));
        if let Some(v) = existing.iter().find(|v| {
            v.version_number == number
                && overlaps(&v.loaders, &spec.loaders)
                && overlaps(&v.game_versions, &spec.game_versions)
        }) {
            return Err(CliError::new(
                Kind::Conflict,
                format!(
                    "version {number} already exists for these loaders and game versions ({})",
                    v.id
                ),
            )
            .hint("Use a new version number, or pass --allow-duplicate."));
        }
    }

    let mut files = Vec::new();
    for path in &spec.files {
        files.push((file_part(path)?, None));
    }
    for (kind, path) in &spec.additional_files {
        files.push((file_part(path)?, Some(kind.clone())));
    }
    let request = VersionCreate {
        project_id: project_id.unwrap_or(project),
        name: spec.name().unwrap_or_default().to_owned(),
        version_number: number,
        changelog,
        dependencies,
        game_versions: spec.game_versions.clone(),
        version_type: spec.channel().to_owned(),
        loaders: spec.loaders.clone(),
        featured: spec.featured(),
        status: spec.status.clone(),
        environment: spec.environment.clone(),
    };
    let version = ctx
        .client
        .create_version(&request, files, spec.primary_index().unwrap_or(0))
        .await?;
    let text = format!(
        "Published {} ({}).\nhttps://modrinth.com/project/{}/version/{}",
        version.name, version.id, version.project_id, version.id
    );
    Ok(Output::new(&version, text).quiet([version.id]))
}

/// Finds a file of a version by name, SHA-1 or SHA-512.
fn find_file<'a>(version: &'a Version, name: &str) -> Result<&'a VersionFile> {
    let matches = |f: &&VersionFile| {
        f.filename == name
            || f.hashes.sha512.eq_ignore_ascii_case(name)
            || f.hashes.sha1.eq_ignore_ascii_case(name)
    };
    version.files.iter().find(matches).ok_or_else(|| {
        let names: Vec<_> = version.files.iter().map(|f| f.filename.as_str()).collect();
        CliError::new(
            Kind::NotFound,
            format!(
                "version {} has no file '{name}'; it has: {}",
                version.id,
                names.join(", ")
            ),
        )
    })
}

async fn edit(ctx: &Ctx, args: VersionEditArgs) -> Result<Output> {
    let spec = PublishSpec {
        game_versions: args.game_versions,
        loaders: args.loaders,
        dependencies: args
            .dependencies
            .iter()
            .map(|d| parse_dependency(d))
            .collect::<Result<_>>()?,
        ..Default::default()
    };
    let mut problems = Problems::default();
    for dependency in &spec.dependencies {
        problems.one_of("dependency type", &dependency.kind, DEPENDENCY_TYPES);
    }
    for path in &args.add_files {
        check_file(path, false, &mut problems);
    }
    let mut file_types = Vec::new();
    for text in &args.file_types {
        match text.split_once('=') {
            Some((kind, file)) => {
                if kind != "none" {
                    problems.one_of("file type", kind, FILE_TYPES);
                }
                file_types.push((kind, file));
            }
            None => problems.error(format!("--file-type '{text}' must have the form TYPE=FILE")),
        }
    }
    check_remote(ctx, &spec, &mut problems).await?;
    problems.finish(ctx)?;

    let changelog = text_or_file(args.changelog, args.changelog_file.as_deref())?;
    let dependencies = resolve_dependencies(ctx, &spec.dependencies).await?;
    let list = |v: Vec<String>| (!v.is_empty()).then_some(v);
    let mut edit = VersionEdit {
        name: args.name,
        version_number: args.number,
        changelog,
        dependencies: (!dependencies.is_empty() || args.clear_dependencies).then_some(dependencies),
        game_versions: list(spec.game_versions),
        version_type: args.channel,
        loaders: list(spec.loaders),
        featured: args.featured,
        status: args.status,
        primary_file: None,
        file_types: None,
    };
    let wants_files = args.primary_file.is_some() || !file_types.is_empty();
    let has_fields = wants_files || serde_json::to_value(&edit).is_ok_and(|v| v != json!({}));
    if !has_fields && args.add_files.is_empty() {
        return Err(CliError::new(Kind::Usage, "nothing to change")
            .hint("See 'modrinthctl version edit --help' for the available options."));
    }

    let mut version = find(ctx, &args.version).await?;
    let added = !args.add_files.is_empty();
    if added {
        let files = args.add_files.iter().map(|p| file_part(p));
        ctx.client
            .add_version_files(&version.id, files.collect::<Result<_>>()?)
            .await?;
        if wants_files && !ctx.dry_run {
            version = ctx.client.get_version(&version.id).await?;
        }
    }
    let partial = |e: CliError| {
        if added {
            e.context("the files were added, but the other changes were not saved")
        } else {
            e
        }
    };
    if let Some(name) = &args.primary_file {
        let file = find_file(&version, name).map_err(partial)?;
        edit.primary_file = Some(("sha512".into(), file.hashes.sha512.clone()));
    }
    if !file_types.is_empty() {
        let types = file_types.iter().map(|(kind, name)| {
            Ok(FileTypeEdit {
                algorithm: "sha512".into(),
                hash: find_file(&version, name)?.hashes.sha512.clone(),
                file_type: (*kind != "none").then(|| (*kind).to_owned()),
            })
        });
        edit.file_types = Some(types.collect::<Result<_>>().map_err(partial)?);
    }
    if has_fields {
        ctx.client
            .edit_version(&version.id, &edit)
            .await
            .map_err(|e| partial(e.into()))?;
    }
    let version = ctx.client.get_version(&version.id).await?;
    // The documentation lists primary_file, but the server may ignore it. Do not claim success.
    if let Some((_, hash)) = &edit.primary_file
        && !ctx.dry_run
        && version.primary_file().map(|f| &f.hashes.sha512) != Some(hash)
    {
        return Err(CliError::new(
            Kind::Api,
            "Modrinth accepted the request but did not change the primary file",
        )
        .hint("Other changes were saved. Change the primary file on the website."));
    }
    let text = format!("Updated version {} ({}).", version.name, version.id);
    Ok(Output::new(&version, text).quiet([version.id]))
}

/// File names come from the API and must not escape the output directory.
fn safe_file_name(name: &str) -> Result<&str> {
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.is_empty() || name == "." || name == ".." || name.contains(bad) {
        return Err(CliError::invalid(format!("unsafe file name '{name}'")));
    }
    Ok(name)
}

async fn download(
    ctx: &Ctx,
    version: &Version,
    directory: &Path,
    names: &[String],
    all: bool,
    force: bool,
) -> Result<Output> {
    let files: Vec<&VersionFile> = if all {
        version.files.iter().collect()
    } else if names.is_empty() {
        version.primary_file().into_iter().collect()
    } else {
        let files = names.iter().map(|n| find_file(version, n));
        files.collect::<Result<_>>()?
    };
    if files.is_empty() {
        return Err(CliError::new(
            Kind::NotFound,
            format!("version {} has no files", version.id),
        ));
    }
    let mut targets = Vec::new();
    for file in files {
        let path = directory.join(safe_file_name(&file.filename)?);
        if path.exists() && !force {
            return Err(CliError::new(
                Kind::Conflict,
                format!("{} already exists", path.display()),
            )
            .hint("Pass --force to overwrite it."));
        }
        targets.push((file, path));
    }
    let io = |what: &Path, e: std::io::Error| {
        CliError::new(Kind::Io, format!("cannot write {}: {e}", what.display()))
    };
    if !ctx.dry_run {
        std::fs::create_dir_all(directory).map_err(|e| io(directory, e))?;
        for (file, path) in &targets {
            // Download next to the target, so a failure never leaves a broken file under its name.
            let part = directory.join(format!(".{}.{}.part", file.filename, std::process::id()));
            let result = match ctx.client.download(&file.url, &part).await {
                Err(e) => Err(e.into()),
                Ok(got) if !got.sha512.eq_ignore_ascii_case(&file.hashes.sha512) => {
                    Err(CliError::invalid(format!(
                        "{}: the SHA-512 hash does not match; the file was discarded",
                        file.filename
                    )))
                }
                Ok(_) => std::fs::rename(&part, path).map_err(|e| io(path, e)),
            };
            if result.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            result?;
        }
    }
    let items: Vec<_> = targets
        .iter()
        .map(|(file, path)| {
            json!({"path": path, "size": file.size, "sha512": file.hashes.sha512, "url": file.url})
        })
        .collect();
    let paths: Vec<_> = targets
        .iter()
        .map(|(_, p)| p.display().to_string())
        .collect();
    let verb = if ctx.dry_run {
        "Would download"
    } else {
        "Downloaded"
    };
    let text = paths.iter().map(|p| format!("{verb} {p}"));
    let text = text.collect::<Vec<_>>().join("\n");
    Ok(Output::list(&items, items.len() as u64, paths, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dependency_specs() {
        let parse = |s| parse_dependency(s).unwrap().to_string();
        assert_eq!(parse("fabric-api"), "required:fabric-api");
        assert_eq!(parse("optional:sodium@0.6.0"), "optional:sodium@0.6.0");
        for bad in ["", "required:", "a@"] {
            assert!(parse_dependency(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unsafe_download_names_are_rejected() {
        for bad in ["../x.jar", "..", "a/b", "a\\b", "C:x", "", "x\n"] {
            assert!(safe_file_name(bad).is_err(), "{bad:?}");
        }
        assert!(safe_file_name("sodium-0.6+mc1.21.jar").is_ok());
    }

    #[test]
    fn primary_file_matches_path_or_name() {
        let mut spec = PublishSpec {
            files: vec!["a/x.jar".into(), "b/y.jar".into()],
            ..Default::default()
        };
        assert_eq!(spec.primary_index(), Some(0));
        spec.primary_file = Some("y.jar".into());
        assert_eq!(spec.primary_index(), Some(1));
        spec.primary_file = Some("z.jar".into());
        assert_eq!(spec.primary_index(), None);
    }

    #[test]
    fn local_check_reports_everything_at_once() {
        let spec = PublishSpec {
            channel: Some("stable".into()),
            files: vec!["missing.exe".into()],
            ..Default::default()
        };
        let errors = check_local(&spec).errors.join("\n");
        for part in [
            "version number",
            "game version",
            "loader",
            "stable",
            "missing.exe",
        ] {
            assert!(errors.contains(part), "{part} not in {errors}");
        }
    }
}
