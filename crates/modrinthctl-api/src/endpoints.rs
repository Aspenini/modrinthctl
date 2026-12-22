//! One method per documented endpoint.

use crate::client::{Body, Client, FilePart, Request};
use crate::models::*;
use crate::{Error, image_content_type};
use reqwest::Method;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const PROJECT_WRITE: &str = "PROJECT_WRITE";
const VERSION_WRITE: &str = "VERSION_WRITE";

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub query: Option<String>,
    /// Outer list is joined with AND, inner lists with OR.
    pub facets: Vec<Vec<String>>,
    /// `relevance`, `downloads`, `follows`, `newest` or `updated`.
    pub index: Option<String>,
    pub offset: u64,
    /// At most 100.
    pub limit: u32,
}

#[derive(Debug, Clone, Default)]
pub struct VersionFilter {
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
    pub featured: Option<bool>,
    pub include_changelog: bool,
}

#[derive(Debug, Clone)]
pub struct GalleryUpload {
    pub extension: String,
    pub bytes: Vec<u8>,
    pub featured: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub ordering: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct GalleryEdit {
    pub featured: Option<bool>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub ordering: Option<i64>,
}

fn json_list(items: &[String]) -> String {
    json!(items).to_string()
}

fn image_body(extension: &str, bytes: Vec<u8>) -> Result<Body, Error> {
    let content_type = image_content_type(extension)
        .ok_or_else(|| Error::InvalidInput(format!("unsupported image type '{extension}'")))?;
    Ok(Body::image(content_type, bytes))
}

/// Projects.
impl Client {
    pub async fn search(&self, search: &SearchQuery) -> Result<SearchResults, Error> {
        let mut query = vec![
            ("offset", search.offset.to_string()),
            ("limit", search.limit.to_string()),
        ];
        if let Some(text) = &search.query {
            query.push(("query", text.clone()));
        }
        if let Some(index) = &search.index {
            query.push(("index", index.clone()));
        }
        if !search.facets.is_empty() {
            query.push(("facets", json!(search.facets).to_string()));
        }
        self.fetch(Request::get(&["search"]).query(query)).await
    }

    /// Accepts an ID or slug, like every `project` parameter of this client.
    pub async fn get_project(&self, project: &str) -> Result<Project, Error> {
        self.fetch(Request::get(&["project", project])).await
    }

    /// Resolves an ID or slug to the permanent project ID.
    pub async fn project_id(&self, project: &str) -> Result<String, Error> {
        let value: Value = self
            .fetch(Request::get(&["project", project, "check"]))
            .await?;
        value["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::Decode {
                path: format!("/project/{project}/check"),
                message: "missing field `id`".into(),
            })
    }

    /// Creates a draft project. The API requires `is_draft` and an empty `initial_versions`.
    pub async fn create_project(
        &self,
        project: &ProjectCreate,
        icon: Option<FilePart>,
    ) -> Result<Project, Error> {
        let mut data =
            serde_json::to_value(project).map_err(|e| Error::InvalidInput(e.to_string()))?;
        data["is_draft"] = json!(true);
        data["initial_versions"] = json!([]);
        let files = icon.map(|i| ("icon".to_owned(), i)).into_iter().collect();
        self.fetch(
            Request::write(Method::POST, &["project"], "PROJECT_CREATE")
                .body(Body::Multipart { data, files }),
        )
        .await
    }

    pub async fn edit_project(&self, project: &str, edit: &ProjectEdit) -> Result<(), Error> {
        self.send(
            Request::write(Method::PATCH, &["project", project], PROJECT_WRITE)
                .body(Body::json(edit)?),
        )
        .await
    }

    pub async fn delete_project(&self, project: &str) -> Result<(), Error> {
        self.send(Request::write(
            Method::DELETE,
            &["project", project],
            "PROJECT_DELETE",
        ))
        .await
    }

    pub async fn set_project_icon(
        &self,
        project: &str,
        extension: &str,
        bytes: Vec<u8>,
    ) -> Result<(), Error> {
        self.send(
            Request::write(Method::PATCH, &["project", project, "icon"], PROJECT_WRITE)
                .query(vec![("ext", extension.to_owned())])
                .body(image_body(extension, bytes)?),
        )
        .await
    }

    pub async fn delete_project_icon(&self, project: &str) -> Result<(), Error> {
        self.send(Request::write(
            Method::DELETE,
            &["project", project, "icon"],
            PROJECT_WRITE,
        ))
        .await
    }

    pub async fn project_dependencies(&self, project: &str) -> Result<ProjectDependencies, Error> {
        self.fetch(Request::get(&["project", project, "dependencies"]))
            .await
    }

    /// `time` is an ISO 8601 timestamp.
    pub async fn schedule_project(
        &self,
        project: &str,
        time: &str,
        requested_status: &str,
    ) -> Result<(), Error> {
        self.send(
            Request::write(
                Method::POST,
                &["project", project, "schedule"],
                PROJECT_WRITE,
            )
            .body(Body::Json(
                json!({"time": time, "requested_status": requested_status}),
            )),
        )
        .await
    }
}

/// Gallery.
impl Client {
    pub async fn add_gallery_image(
        &self,
        project: &str,
        image: GalleryUpload,
    ) -> Result<(), Error> {
        let mut query = vec![
            ("ext", image.extension.clone()),
            ("featured", image.featured.to_string()),
        ];
        query.extend(image.title.map(|v| ("title", v)));
        query.extend(image.description.map(|v| ("description", v)));
        query.extend(image.ordering.map(|v| ("ordering", v.to_string())));
        self.send(
            Request::write(
                Method::POST,
                &["project", project, "gallery"],
                PROJECT_WRITE,
            )
            .query(query)
            .body(image_body(&image.extension, image.bytes)?),
        )
        .await
    }

    /// `url` is [`GalleryImage::url`].
    pub async fn edit_gallery_image(
        &self,
        project: &str,
        url: &str,
        edit: &GalleryEdit,
    ) -> Result<(), Error> {
        let mut query = vec![("url", url.to_owned())];
        query.extend(edit.featured.map(|v| ("featured", v.to_string())));
        query.extend(edit.title.clone().map(|v| ("title", v)));
        query.extend(edit.description.clone().map(|v| ("description", v)));
        query.extend(edit.ordering.map(|v| ("ordering", v.to_string())));
        self.send(
            Request::write(
                Method::PATCH,
                &["project", project, "gallery"],
                PROJECT_WRITE,
            )
            .query(query),
        )
        .await
    }

    pub async fn delete_gallery_image(&self, project: &str, url: &str) -> Result<(), Error> {
        self.send(
            Request::write(
                Method::DELETE,
                &["project", project, "gallery"],
                PROJECT_WRITE,
            )
            .query(vec![("url", url.to_owned())]),
        )
        .await
    }
}

/// Versions and files.
impl Client {
    pub async fn list_versions(
        &self,
        project: &str,
        filter: &VersionFilter,
    ) -> Result<Vec<Version>, Error> {
        let mut query = vec![("include_changelog", filter.include_changelog.to_string())];
        if !filter.loaders.is_empty() {
            query.push(("loaders", json_list(&filter.loaders)));
        }
        if !filter.game_versions.is_empty() {
            query.push(("game_versions", json_list(&filter.game_versions)));
        }
        query.extend(filter.featured.map(|v| ("featured", v.to_string())));
        self.fetch(Request::get(&["project", project, "version"]).query(query))
            .await
    }

    pub async fn get_version(&self, id: &str) -> Result<Version, Error> {
        self.fetch(Request::get(&["version", id])).await
    }

    /// Looks a version up by ID or number. For duplicate numbers the API returns the oldest match.
    pub async fn get_project_version(
        &self,
        project: &str,
        id_or_number: &str,
    ) -> Result<Version, Error> {
        self.fetch(Request::get(&["project", project, "version", id_or_number]))
            .await
    }

    /// Publishes a version. `files` holds each file with its optional file type; `primary` is an
    /// index into it. This request is never retried once it may have reached the server.
    pub async fn create_version(
        &self,
        version: &VersionCreate,
        files: Vec<(FilePart, Option<String>)>,
        primary: usize,
    ) -> Result<Version, Error> {
        let mut data =
            serde_json::to_value(version).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let part_name = |i: usize| format!("file-{i}");
        data["file_parts"] = json!((0..files.len()).map(part_name).collect::<Vec<_>>());
        if !files.is_empty() {
            if primary >= files.len() {
                return Err(Error::InvalidInput("primary file is out of range".into()));
            }
            data["primary_file"] = json!(part_name(primary));
        }
        let types: Map<String, Value> = files
            .iter()
            .enumerate()
            .filter_map(|(i, (_, kind))| Some((part_name(i), json!(kind.as_ref()?))))
            .collect();
        if !types.is_empty() {
            data["file_types"] = Value::Object(types);
        }
        let files = files
            .into_iter()
            .enumerate()
            .map(|(i, (file, _))| (part_name(i), file))
            .collect();
        self.fetch(
            Request::write(Method::POST, &["version"], "VERSION_CREATE")
                .body(Body::Multipart { data, files }),
        )
        .await
    }

    pub async fn edit_version(&self, id: &str, edit: &VersionEdit) -> Result<(), Error> {
        self.send(
            Request::write(Method::PATCH, &["version", id], VERSION_WRITE).body(Body::json(edit)?),
        )
        .await
    }

    pub async fn delete_version(&self, id: &str) -> Result<(), Error> {
        self.send(Request::write(
            Method::DELETE,
            &["version", id],
            "VERSION_DELETE",
        ))
        .await
    }

    pub async fn schedule_version(
        &self,
        id: &str,
        time: &str,
        requested_status: &str,
    ) -> Result<(), Error> {
        self.send(
            Request::write(Method::POST, &["version", id, "schedule"], VERSION_WRITE).body(
                Body::Json(json!({"time": time, "requested_status": requested_status})),
            ),
        )
        .await
    }

    pub async fn add_version_files(&self, id: &str, files: Vec<FilePart>) -> Result<(), Error> {
        let files = files.into_iter().enumerate();
        self.send(
            Request::write(Method::POST, &["version", id, "file"], VERSION_WRITE).body(
                Body::Multipart {
                    data: json!({}),
                    files: files.map(|(i, f)| (format!("file-{i}"), f)).collect(),
                },
            ),
        )
        .await
    }

    /// Maps each known hash to its version. Unknown hashes are missing from the result.
    pub async fn versions_from_hashes(
        &self,
        algorithm: &str,
        hashes: &[String],
    ) -> Result<BTreeMap<String, Version>, Error> {
        self.fetch(Request {
            method: Method::POST,
            ..Request::get(&["version_files"]).body(Body::Json(
                json!({"algorithm": algorithm, "hashes": hashes}),
            ))
        })
        .await
    }

    /// Latest version of the project each hash belongs to, for the given loaders and game versions.
    pub async fn latest_versions_from_hashes(
        &self,
        algorithm: &str,
        hashes: &[String],
        loaders: &[String],
        game_versions: &[String],
        channels: &[String],
    ) -> Result<BTreeMap<String, Version>, Error> {
        let mut body = json!({
            "algorithm": algorithm,
            "hashes": hashes,
            "loaders": loaders,
            "game_versions": game_versions,
        });
        if !channels.is_empty() {
            body["version_types"] = json!(channels);
        }
        self.fetch(Request {
            method: Method::POST,
            ..Request::get(&["version_files", "update"]).body(Body::Json(body))
        })
        .await
    }

    pub async fn delete_file(
        &self,
        algorithm: &str,
        hash: &str,
        version_id: Option<&str>,
    ) -> Result<(), Error> {
        let mut query = vec![("algorithm", algorithm.to_owned())];
        query.extend(version_id.map(|v| ("version_id", v.to_owned())));
        self.send(
            Request::write(Method::DELETE, &["version_file", hash], VERSION_WRITE).query(query),
        )
        .await
    }
}

/// Users and teams.
impl Client {
    /// The user the token belongs to. Needs the `USER_READ` scope.
    pub async fn current_user(&self) -> Result<User, Error> {
        if !self.has_token() {
            return Err(Error::MissingToken {
                required_scope: Some("USER_READ"),
            });
        }
        self.fetch(Request {
            scope: Some("USER_READ"),
            ..Request::get(&["user"])
        })
        .await
    }

    pub async fn get_user(&self, user: &str) -> Result<User, Error> {
        self.fetch(Request::get(&["user", user])).await
    }

    pub async fn user_projects(&self, user: &str) -> Result<Vec<Project>, Error> {
        self.fetch(Request::get(&["user", user, "projects"])).await
    }

    /// Projects a user follows. Only the user's own token has access.
    pub async fn followed_projects(&self, user: &str) -> Result<Vec<Project>, Error> {
        self.fetch(Request {
            scope: Some("USER_READ"),
            ..Request::get(&["user", user, "follows"])
        })
        .await
    }

    pub async fn project_members(&self, project: &str) -> Result<Vec<TeamMember>, Error> {
        self.fetch(Request::get(&["project", project, "members"]))
            .await
    }

    /// Invites a user. The API accepts only user IDs here, not usernames.
    pub async fn add_team_member(&self, team: &str, user_id: &str) -> Result<(), Error> {
        self.send(
            Request::write(Method::POST, &["team", team, "members"], PROJECT_WRITE)
                .body(Body::Json(json!({"user_id": user_id}))),
        )
        .await
    }

    pub async fn join_team(&self, team: &str) -> Result<(), Error> {
        self.send(Request::write(
            Method::POST,
            &["team", team, "join"],
            PROJECT_WRITE,
        ))
        .await
    }

    pub async fn edit_team_member(
        &self,
        team: &str,
        user_id: &str,
        edit: &TeamMemberEdit,
    ) -> Result<(), Error> {
        self.send(
            Request::write(
                Method::PATCH,
                &["team", team, "members", user_id],
                PROJECT_WRITE,
            )
            .body(Body::json(edit)?),
        )
        .await
    }

    pub async fn remove_team_member(&self, team: &str, user_id: &str) -> Result<(), Error> {
        self.send(Request::write(
            Method::DELETE,
            &["team", team, "members", user_id],
            PROJECT_WRITE,
        ))
        .await
    }

    pub async fn transfer_team(&self, team: &str, user_id: &str) -> Result<(), Error> {
        self.send(
            Request::write(Method::PATCH, &["team", team, "owner"], PROJECT_WRITE)
                .body(Body::Json(json!({"user_id": user_id}))),
        )
        .await
    }
}

/// Tags: the values the API accepts for metadata.
impl Client {
    pub async fn categories(&self) -> Result<Vec<Category>, Error> {
        self.fetch(Request::get(&["tag", "category"])).await
    }

    pub async fn loaders(&self) -> Result<Vec<Loader>, Error> {
        self.fetch(Request::get(&["tag", "loader"])).await
    }

    pub async fn game_versions(&self) -> Result<Vec<GameVersion>, Error> {
        self.fetch(Request::get(&["tag", "game_version"])).await
    }

    /// Deprecated by Modrinth in favour of SPDX identifiers, but still documented.
    pub async fn licenses(&self) -> Result<Vec<NamedTag>, Error> {
        self.fetch(Request::get(&["tag", "license"])).await
    }

    pub async fn license(&self, id: &str) -> Result<LicenseText, Error> {
        self.fetch(Request::get(&["tag", "license", id])).await
    }

    pub async fn donation_platforms(&self) -> Result<Vec<NamedTag>, Error> {
        self.fetch(Request::get(&["tag", "donation_platform"]))
            .await
    }

    pub async fn project_types(&self) -> Result<Vec<String>, Error> {
        self.fetch(Request::get(&["tag", "project_type"])).await
    }
}
