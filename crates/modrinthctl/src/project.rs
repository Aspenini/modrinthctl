use crate::cli::{Links, ProjectCommand, ProjectCreateArgs, ProjectEditArgs, SearchArgs};
use crate::ctx::*;
use modrinthctl_api::{
    DonationUrl, FilePart, MAX_ICON_BYTES, MAX_SEARCH_LIMIT, Project, ProjectCreate, ProjectEdit,
    SearchQuery,
};
use serde_json::json;
use std::path::Path;

pub async fn run(ctx: &Ctx, command: ProjectCommand) -> Result<Output> {
    match command {
        ProjectCommand::List { user } => {
            let user = match user {
                Some(user) => user,
                None => ctx.client.current_user().await?.id,
            };
            Ok(project_list(&ctx.client.user_projects(&user).await?))
        }
        ProjectCommand::Search(args) => search(ctx, args).await,
        ProjectCommand::Get { project } => {
            Ok(project_output(&ctx.client.get_project(&project).await?))
        }
        ProjectCommand::Create(args) => create(ctx, *args).await,
        ProjectCommand::Edit(args) => edit(ctx, *args).await,
        ProjectCommand::Delete { project } => {
            let project = ctx.client.get_project(&project).await?;
            ctx.confirm(&format!(
                "Permanently delete project '{}' ({}) and all of its versions?",
                project.title, project.id
            ))?;
            ctx.client.delete_project(&project.id).await?;
            Ok(Output::new(
                json!({"deleted": true, "id": project.id, "slug": project.slug}),
                format!("Deleted project {}.", project.title),
            ))
        }
        ProjectCommand::Dependencies { project } => {
            let found = ctx.client.project_dependencies(&project).await?;
            let mut rows: Vec<Vec<String>> = Vec::new();
            for p in &found.projects {
                rows.push(vec!["project".into(), p.id.clone(), p.title.clone()]);
            }
            for v in &found.versions {
                rows.push(vec!["version".into(), v.id.clone(), v.name.clone()]);
            }
            let ids: Vec<_> = rows.iter().map(|r| r[1].clone()).collect();
            Ok(Output::new(&found, table(&["KIND", "ID", "NAME"], rows)).quiet(ids))
        }
        ProjectCommand::Schedule { project, schedule } => {
            let id = ctx.client.project_id(&project).await?;
            ctx.client
                .schedule_project(&id, &schedule.time, &schedule.status)
                .await?;
            Ok(Output::new(
                json!({"id": id, "time": schedule.time, "requested_status": schedule.status}),
                format!("Scheduled {project} for {}.", schedule.time),
            ))
        }
    }
}

pub fn project_list(projects: &[Project]) -> Output {
    let rows = projects
        .iter()
        .map(|p| {
            vec![
                p.id.clone(),
                p.slug.clone().unwrap_or_default(),
                p.project_type.clone(),
                p.status.clone(),
                p.downloads.to_string(),
                p.title.clone(),
            ]
        })
        .collect();
    Output::list(
        projects,
        projects.len() as u64,
        projects.iter().map(|p| p.id.as_str()),
        table(&["ID", "SLUG", "TYPE", "STATUS", "DOWNLOADS", "NAME"], rows),
    )
}

fn project_output(p: &Project) -> Output {
    let opt = |v: &Option<String>| v.clone().unwrap_or_default();
    let mut text = fields(&[
        ("Name", p.title.clone()),
        ("ID", p.id.clone()),
        ("Slug", opt(&p.slug)),
        ("Summary", p.description.clone()),
        ("Type", p.project_type.clone()),
        ("Status", p.status.clone()),
        ("Requested status", opt(&p.requested_status)),
        ("Organization ID", opt(&p.organization)),
        ("Categories", p.categories.join(", ")),
        ("More categories", p.additional_categories.join(", ")),
        (
            "License",
            p.license.as_ref().map(|l| l.id.clone()).unwrap_or_default(),
        ),
        ("Client side", opt(&p.client_side)),
        ("Server side", opt(&p.server_side)),
        ("Environments", p.environment.join(", ")),
        ("Loaders", p.loaders.join(", ")),
        ("Game versions", p.game_versions.join(", ")),
        ("Downloads", p.downloads.to_string()),
        ("Followers", p.followers.to_string()),
        ("Icon", opt(&p.icon_url)),
        ("Source", opt(&p.source_url)),
        ("Issues", opt(&p.issues_url)),
        ("Wiki", opt(&p.wiki_url)),
        ("Discord", opt(&p.discord_url)),
        (
            "Donations",
            p.donation_urls
                .iter()
                .flatten()
                .map(|d| format!("{}={}", d.id, d.url))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ("Gallery images", p.gallery.len().to_string()),
    ]);
    if !p.body.is_empty() {
        text = format!("{text}\n\n{}", p.body);
    }
    Output::new(p, text).quiet([&*p.id])
}

async fn search(ctx: &Ctx, args: SearchArgs) -> Result<Output> {
    let mut facets: Vec<Vec<String>> = Vec::new();
    let mut any_of = |name: &str, values: &[String]| {
        if !values.is_empty() {
            facets.push(values.iter().map(|v| format!("{name}:{v}")).collect());
        }
    };
    any_of("project_type", &args.project_types);
    // Modrinth stores loaders as categories in the search index.
    any_of("categories", &args.loaders);
    any_of("versions", &args.game_versions);
    any_of("license", &args.licenses);
    any_of("environment", &args.environments);
    for category in &args.categories {
        any_of("categories", std::slice::from_ref(category));
    }
    if let Some(raw) = &args.facets {
        let more: Vec<Vec<String>> = serde_json::from_str(raw).map_err(|e| {
            CliError::invalid(format!(
                "--facets must be a JSON array of string arrays: {e}"
            ))
        })?;
        facets.extend(more);
    }
    let mut hits = Vec::new();
    let mut total = 0;
    // A limit of zero still asks for the total.
    loop {
        let page = SearchQuery {
            query: args.query.clone(),
            facets: facets.clone(),
            index: Some(args.sort.clone()),
            offset: args.offset + hits.len() as u64,
            limit: (args.limit - hits.len() as u64).min(MAX_SEARCH_LIMIT.into()) as u32,
        };
        let page = ctx.client.search(&page).await?;
        total = page.total_hits.max(total);
        let received = page.hits.len();
        hits.extend(page.hits);
        hits.truncate(args.limit as usize);
        let end = args.offset + hits.len() as u64;
        if received == 0 || hits.len() as u64 >= args.limit || end >= total {
            break;
        }
    }
    let rows = hits
        .iter()
        .map(|h| {
            vec![
                h.project_id.clone(),
                h.slug.clone().unwrap_or_default(),
                h.project_type.clone(),
                h.downloads.to_string(),
                h.author.clone(),
                h.title.clone(),
            ]
        })
        .collect();
    let text = table(&["ID", "SLUG", "TYPE", "DOWNLOADS", "AUTHOR", "NAME"], rows);
    let ids: Vec<_> = hits.iter().map(|h| h.project_id.clone()).collect();
    let mut output = Output::list(&hits, total, ids, text);
    output.data["offset"] = json!(args.offset);
    output.data["limit"] = json!(args.limit);
    Ok(output)
}

/// The slug pattern from the API documentation: ^[\w!@$()`.+,"\-']{3,64}$
fn check_slug(slug: &str) -> Result<()> {
    let valid = |c: char| c.is_alphanumeric() || "_!@$()`.+,\"-'".contains(c);
    if (3..=64).contains(&slug.chars().count()) && slug.chars().all(valid) {
        Ok(())
    } else {
        Err(CliError::invalid(format!(
            "invalid slug '{slug}': use 3 to 64 letters, digits or any of _!@$()`.+,\"-'"
        )))
    }
}

fn check_url(name: &str, url: &Option<String>) -> Result<()> {
    match url {
        Some(url) if !url.starts_with("https://") && !url.starts_with("http://") => Err(
            CliError::invalid(format!("{name} must be a full URL, got '{url}'")),
        ),
        _ => Ok(()),
    }
}

/// Checks links and turns `PLATFORM=URL` into donation links with the platform's display name.
async fn check_links(ctx: &Ctx, links: &Links) -> Result<Vec<DonationUrl>> {
    check_url("--source-url", &links.source_url)?;
    check_url("--issues-url", &links.issues_url)?;
    check_url("--wiki-url", &links.wiki_url)?;
    check_url("--discord-url", &links.discord_url)?;
    if links.donations.is_empty() {
        return Ok(Vec::new());
    }
    let platforms = ctx.client.donation_platforms().await?;
    let mut donations = Vec::new();
    for spec in &links.donations {
        let (id, url) = spec.split_once('=').ok_or_else(|| {
            CliError::invalid(format!(
                "--donation '{spec}' must have the form PLATFORM=URL"
            ))
        })?;
        check_url("--donation", &Some(url.into()))?;
        let platform = platforms.iter().find(|p| p.short == id).ok_or_else(|| {
            let known: Vec<_> = platforms.iter().map(|p| p.short.as_str()).collect();
            CliError::invalid(format!(
                "unknown donation platform '{id}'; accepted: {}",
                known.join(", ")
            ))
        })?;
        donations.push(DonationUrl {
            id: id.into(),
            platform: platform.name.clone(),
            url: url.into(),
        });
    }
    Ok(donations)
}

async fn check_categories(ctx: &Ctx, categories: &[String]) -> Result<()> {
    if categories.is_empty() {
        return Ok(());
    }
    let known = ctx.client.categories().await?;
    let unknown: Vec<_> = categories
        .iter()
        .filter(|c| !known.iter().any(|k| k.name == **c))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(
            CliError::invalid(format!("unknown categories: {}", unknown.join(", ")))
                .hint("List accepted values with 'modrinthctl tag categories'."),
        )
    }
}

async fn check_license(ctx: &Ctx, license: &str) -> Result<()> {
    // Custom licenses and SPDX expressions have no entry of their own.
    if license.starts_with("LicenseRef-") || license.contains(char::is_whitespace) {
        return Ok(());
    }
    match ctx.client.license(license).await {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.status(), Some(400 | 404)) => Err(CliError::invalid(format!(
            "'{license}' is not an SPDX license ID"
        ))
        .hint("See https://spdx.org/licenses, or use LicenseRef-NAME for a custom license.")),
        Err(e) => Err(e.into()),
    }
}

async fn create(ctx: &Ctx, args: ProjectCreateArgs) -> Result<Output> {
    check_slug(&args.slug)?;
    check_url("--license-url", &args.license_url)?;
    let icon = match &args.icon {
        Some(path) => Some(FilePart {
            bytes: read_image(path, MAX_ICON_BYTES)?.1,
            file_name: file_name(path),
        }),
        None => None,
    };
    let body = text_or_file(args.description, args.description_file.as_deref())?;
    let all: Vec<_> = [&args.categories[..], &args.additional_categories].concat();
    check_categories(ctx, &all).await?;
    check_license(ctx, &args.license).await?;
    let donation_urls = check_links(ctx, &args.links).await?;
    match ctx.client.project_id(&args.slug).await {
        Ok(id) => {
            return Err(CliError::new(
                Kind::Conflict,
                format!("the slug '{}' is already used by project {id}", args.slug),
            ));
        }
        Err(e) if e.status() == Some(404) => {}
        Err(e) => return Err(e.into()),
    }
    let project = ctx
        .client
        .create_project(
            &ProjectCreate {
                slug: args.slug,
                title: args.name,
                description: args.summary,
                body: body.unwrap_or_default(),
                project_type: args.project_type,
                categories: args.categories,
                additional_categories: args.additional_categories,
                client_side: args.client_side,
                server_side: args.server_side,
                license_id: args.license,
                license_url: args.license_url,
                issues_url: args.links.issues_url,
                source_url: args.links.source_url,
                wiki_url: args.links.wiki_url,
                discord_url: args.links.discord_url,
                donation_urls,
                requested_status: args.requested_status,
            },
            icon,
        )
        .await?;
    let text = format!(
        "Created draft project {} ({}). Publish a version, then submit it for review with \
         'modrinthctl project edit {} --status processing'.",
        project.title, project.id, project.id
    );
    Ok(Output::new(&project, text).quiet([project.id]))
}

async fn edit(ctx: &Ctx, args: ProjectEditArgs) -> Result<Output> {
    if let Some(slug) = &args.slug {
        check_slug(slug)?;
    }
    check_url("--license-url", &args.license_url)?;
    let icon = args
        .icon
        .as_deref()
        .map(|path: &Path| read_image(path, MAX_ICON_BYTES))
        .transpose()?;
    let body = text_or_file(args.description, args.description_file.as_deref())?;

    let cleared = |name: &str| args.clear.iter().any(|c| c == name);
    let clearable = |name: &str, value: Option<String>| match (value, cleared(name)) {
        (Some(_), true) => Err(CliError::new(
            Kind::Usage,
            format!("--{name} cannot be set and cleared at the same time"),
        )),
        (None, true) => Ok(Some(None)),
        (value, false) => Ok(value.map(Some)),
    };
    let set = |values: Option<Vec<String>>| {
        // `--categories ""` parses as one empty value and means an empty list.
        values.map(|v| v.into_iter().filter(|c| !c.is_empty()).collect::<Vec<_>>())
    };
    let categories = set(args.categories);
    let additional_categories = set(args.additional_categories);
    let all: Vec<_> = [&categories, &additional_categories]
        .into_iter()
        .flatten()
        .flatten()
        .cloned()
        .collect();
    check_categories(ctx, &all).await?;
    if let Some(license) = &args.license {
        check_license(ctx, license).await?;
    }
    let donations = check_links(ctx, &args.links).await?;
    if !donations.is_empty() && cleared("donations") {
        return Err(CliError::new(
            Kind::Usage,
            "--donation cannot be used with --clear donations",
        ));
    }
    let edit = ProjectEdit {
        title: args.name,
        slug: args.slug,
        description: args.summary,
        body,
        categories,
        additional_categories,
        client_side: args.client_side,
        server_side: args.server_side,
        status: args.status,
        requested_status: clearable("requested-status", args.requested_status)?,
        license_id: args.license,
        license_url: clearable("license-url", args.license_url)?,
        issues_url: clearable("issues-url", args.links.issues_url)?,
        source_url: clearable("source-url", args.links.source_url)?,
        wiki_url: clearable("wiki-url", args.links.wiki_url)?,
        discord_url: clearable("discord-url", args.links.discord_url)?,
        donation_urls: (!donations.is_empty() || cleared("donations")).then_some(donations),
    };
    let has_fields = serde_json::to_value(&edit).is_ok_and(|v| v != json!({}));
    if !has_fields && icon.is_none() && !args.remove_icon {
        return Err(CliError::new(Kind::Usage, "nothing to change")
            .hint("See 'modrinthctl project edit --help' for the available options."));
    }

    // The ID stays valid even if this edit changes the slug.
    let id = ctx.client.project_id(&args.project).await?;
    if args.remove_icon {
        ctx.confirm(&format!("Remove the icon of project '{}'?", args.project))?;
    }
    if has_fields {
        ctx.client.edit_project(&id, &edit).await?;
    }
    let icon_result = match icon {
        Some((ext, bytes)) => ctx.client.set_project_icon(&id, &ext, bytes).await,
        None if args.remove_icon => ctx.client.delete_project_icon(&id).await,
        None => Ok(()),
    };
    icon_result.map_err(|e| {
        let error = CliError::from(e);
        if has_fields {
            error.context("the other changes were saved, but the icon was not changed")
        } else {
            error
        }
    })?;
    let project = ctx.client.get_project(&id).await?;
    let text = format!("Updated project {} ({}).", project.title, project.id);
    Ok(Output::new(&project, text).quiet([project.id]))
}

#[cfg(test)]
mod tests {
    use super::check_slug;

    #[test]
    fn slug_follows_documented_pattern() {
        for good in ["abc", "my_project", "a-b.c+d", "wow!@$"] {
            assert!(check_slug(good).is_ok(), "{good}");
        }
        for bad in ["ab", "has space", "a/b/c", &"x".repeat(65)] {
            assert!(check_slug(bad).is_err(), "{bad}");
        }
    }
}
