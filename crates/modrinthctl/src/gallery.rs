use crate::cli::GalleryCommand;
use crate::ctx::*;
use modrinthctl_api::{GalleryEdit, GalleryImage, GalleryUpload, MAX_GALLERY_BYTES, Project};
use serde_json::json;
use std::collections::HashSet;

pub async fn run(ctx: &Ctx, command: GalleryCommand) -> Result<Output> {
    match command {
        GalleryCommand::List { project } => {
            let project = load(ctx, &project).await?;
            Ok(gallery_output(&project.gallery))
        }
        GalleryCommand::Upload {
            project,
            files,
            titles,
            descriptions,
            featured,
            ordering,
        } => {
            for (option, values) in [("--title", &titles), ("--description", &descriptions)] {
                if values.len() > files.len() {
                    return Err(CliError::new(
                        Kind::Usage,
                        format!("{option} was given more often than there are files"),
                    ));
                }
            }
            // Check all files first, so a bad one does not leave a partial upload.
            let images = files
                .iter()
                .map(|f| read_image(f, MAX_GALLERY_BYTES))
                .collect::<Result<Vec<_>>>()?;
            let before = load(ctx, &project).await?;
            let next = before.gallery.iter().map(|i| i.ordering + 1).max();
            let start = ordering.or(next).unwrap_or(0);
            let count = images.len();
            for (i, (extension, bytes)) in images.into_iter().enumerate() {
                let image = GalleryUpload {
                    extension,
                    bytes,
                    featured: featured && i == 0,
                    title: titles.get(i).cloned(),
                    description: descriptions.get(i).cloned(),
                    ordering: Some(start.saturating_add(i as i64)),
                };
                let result = ctx.client.add_gallery_image(&before.id, image).await;
                result.map_err(|e| {
                    CliError::from(e).context(format!(
                        "{i} of {count} images were uploaded; failed at {}",
                        files[i].display()
                    ))
                })?;
            }
            // The API does not return the new images, so compare with the previous state.
            let known: HashSet<_> = before.gallery.iter().map(|i| &i.url).collect();
            let mut added = load(ctx, &before.id).await?.gallery;
            added.retain(|i| !known.contains(&i.url));
            let text = format!("Uploaded {count} image(s).\n{}", gallery_table(&added));
            let urls = added.iter().map(|i| i.url.as_str());
            Ok(Output::list(&added, added.len() as u64, urls, text))
        }
        GalleryCommand::Edit {
            project,
            image,
            title,
            description,
            featured,
            ordering,
        } => {
            if title.is_none() && description.is_none() && featured.is_none() && ordering.is_none()
            {
                return Err(CliError::new(Kind::Usage, "nothing to change")
                    .hint("Use --title, --description, --featured or --ordering."));
            }
            if title.as_deref() == Some("") || description.as_deref() == Some("") {
                return Err(CliError::invalid(
                    "the API cannot clear a title or description; upload the image again instead",
                ));
            }
            let project = load(ctx, &project).await?;
            let url = select(&project.gallery, &image)?.url.clone();
            let edit = GalleryEdit {
                featured,
                title,
                description,
                ordering,
            };
            ctx.client
                .edit_gallery_image(&project.id, &url, &edit)
                .await?;
            let after = load(ctx, &project.id).await?;
            let image = select(&after.gallery, &url)?;
            Ok(Output::new(image, format!("Updated image {url}.")).quiet([url]))
        }
        GalleryCommand::Delete { project, images } => {
            let project = load(ctx, &project).await?;
            let selected = select_all(&project.gallery, &images)?;
            let list: Vec<_> = selected
                .iter()
                .map(|i| format!("  {} {}", i.url, i.title.as_deref().unwrap_or("")))
                .collect();
            ctx.confirm(&format!(
                "Permanently delete {} image(s) from '{}'?\n{}\nDelete?",
                selected.len(),
                project.title,
                list.join("\n")
            ))?;
            for (done, image) in selected.iter().enumerate() {
                let result = ctx.client.delete_gallery_image(&project.id, &image.url);
                result.await.map_err(|e| {
                    CliError::from(e).context(format!(
                        "{done} of {} images were deleted; failed at {}",
                        selected.len(),
                        image.url
                    ))
                })?;
            }
            let urls: Vec<_> = selected.iter().map(|i| &i.url).collect();
            Ok(Output::new(
                json!({"deleted": true, "urls": urls}),
                format!("Deleted {} image(s).", urls.len()),
            ))
        }
        GalleryCommand::Reorder { project, order } => {
            let project = load(ctx, &project).await?;
            let mut wanted = select_all(&project.gallery, &order)?;
            let listed: HashSet<_> = wanted.iter().map(|i| &i.url).collect();
            let rest: Vec<_> = project
                .gallery
                .iter()
                .filter(|i| !listed.contains(&i.url))
                .collect();
            wanted.extend(rest);
            let mut done = 0;
            for (position, image) in wanted.iter().enumerate() {
                let ordering = position as i64;
                if image.ordering == ordering {
                    continue;
                }
                let edit = GalleryEdit {
                    ordering: Some(ordering),
                    ..Default::default()
                };
                let result = ctx
                    .client
                    .edit_gallery_image(&project.id, &image.url, &edit);
                result.await.map_err(|e| {
                    CliError::from(e).context(format!(
                        "the order is incomplete: {done} image(s) were moved; run the command \
                         again with image URLs"
                    ))
                })?;
                done += 1;
            }
            Ok(gallery_output(&load(ctx, &project.id).await?.gallery))
        }
    }
}

/// Loads a project with its gallery in display order: by ordering, then by title.
async fn load(ctx: &Ctx, project: &str) -> Result<Project> {
    let mut project = ctx.client.get_project(project).await?;
    project
        .gallery
        .sort_by(|a, b| (a.ordering, &a.title).cmp(&(b.ordering, &b.title)));
    Ok(project)
}

/// Finds an image by URL or by its number in the list, starting at 1.
fn select<'a>(gallery: &'a [GalleryImage], selector: &str) -> Result<&'a GalleryImage> {
    let found = match selector.parse::<usize>() {
        Ok(number) => number.checked_sub(1).and_then(|i| gallery.get(i)),
        Err(_) => gallery.iter().find(|image| {
            let raw = image.extra.get("raw_url").and_then(|v| v.as_str());
            image.url == selector || raw == Some(selector)
        }),
    };
    found.ok_or_else(|| {
        CliError::new(
            Kind::NotFound,
            format!(
                "no gallery image '{selector}'; the gallery has {} image(s)",
                gallery.len()
            ),
        )
        .hint("Use a URL or number from 'modrinthctl gallery list'.")
    })
}

fn select_all<'a>(gallery: &'a [GalleryImage], names: &[String]) -> Result<Vec<&'a GalleryImage>> {
    let mut seen = HashSet::new();
    names
        .iter()
        .map(|name| {
            let image = select(gallery, name)?;
            if seen.insert(&image.url) {
                Ok(image)
            } else {
                Err(CliError::invalid(format!(
                    "image '{name}' was given more than once"
                )))
            }
        })
        .collect()
}

fn gallery_table(images: &[GalleryImage]) -> String {
    let rows = images
        .iter()
        .enumerate()
        .map(|(i, image)| {
            vec![
                (i + 1).to_string(),
                image.ordering.to_string(),
                if image.featured { "yes" } else { "" }.into(),
                image.title.clone().unwrap_or_default(),
                image.url.clone(),
            ]
        })
        .collect();
    table(&["#", "ORDERING", "FEATURED", "TITLE", "URL"], rows)
}

fn gallery_output(images: &[GalleryImage]) -> Output {
    let urls = images.iter().map(|i| i.url.as_str());
    Output::list(images, images.len() as u64, urls, gallery_table(images))
}
