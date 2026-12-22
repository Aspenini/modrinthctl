//! Users, teams, file hashes and tags.

use crate::cli::{FileCommand, TagCommand, TeamCommand, UserCommand};
use crate::ctx::*;
use crate::project::project_list;
use modrinthctl_api::{NamedTag, PERMISSIONS, TeamMember, TeamMemberEdit, Version};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

pub async fn user(ctx: &Ctx, command: UserCommand) -> Result<Output> {
    match command {
        UserCommand::Get { user } => {
            let user = match user {
                Some(user) => ctx.client.get_user(&user).await?,
                None => ctx.client.current_user().await?,
            };
            let text = fields(&[
                ("Username", user.username.clone()),
                ("ID", user.id.clone()),
                ("Name", user.name.clone().unwrap_or_default()),
                ("Role", user.role.clone()),
                ("Created", user.created.clone()),
                ("Bio", user.bio.clone().unwrap_or_default()),
            ]);
            Ok(Output::new(&user, text).quiet([user.id]))
        }
        UserCommand::Projects { user } => {
            let user = match user {
                Some(user) => user,
                None => ctx.client.current_user().await?.id,
            };
            Ok(project_list(&ctx.client.user_projects(&user).await?))
        }
        UserCommand::Follows => {
            let user = ctx.client.current_user().await?;
            Ok(project_list(&ctx.client.followed_projects(&user.id).await?))
        }
    }
}

fn permission_names(bits: u64) -> Vec<&'static str> {
    let set = PERMISSIONS
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0);
    set.map(|(_, name)| *name).collect()
}

/// Parses permission names, `all`, `none` or a number into the API's bitfield.
fn parse_permissions(values: &[String]) -> Result<Option<u64>> {
    let all = (1 << PERMISSIONS.len()) - 1;
    match values {
        [] => return Ok(None),
        [one] if one == "all" => return Ok(Some(all)),
        [one] if one == "none" => return Ok(Some(0)),
        [one] if one.parse::<u64>().is_ok_and(|n| n <= all) => return Ok(one.parse().ok()),
        _ => {}
    }
    let mut bits = 0;
    for name in values {
        let bit = PERMISSIONS.iter().position(|p| p == name).ok_or_else(|| {
            CliError::invalid(format!(
                "unknown permission '{name}'; accepted: {}",
                PERMISSIONS.join(", ")
            ))
        })?;
        bits |= 1 << bit;
    }
    Ok(Some(bits))
}

fn members_output(members: &[TeamMember]) -> Output {
    let rows = members
        .iter()
        .map(|m| {
            vec![
                m.user.id.clone(),
                m.user.username.clone(),
                m.role.clone(),
                if m.accepted { "yes" } else { "invited" }.into(),
                m.permissions
                    .map(|p| permission_names(p).join(","))
                    .unwrap_or_default(),
            ]
        })
        .collect();
    Output::list(
        members,
        members.len() as u64,
        members.iter().map(|m| m.user.id.as_str()),
        table(
            &["USER ID", "USERNAME", "ROLE", "ACCEPTED", "PERMISSIONS"],
            rows,
        ),
    )
}

pub async fn team(ctx: &Ctx, command: TeamCommand) -> Result<Output> {
    let client = &ctx.client;
    // The API addresses teams and users by ID, so both are looked up first.
    let resolve = async |project: &str, user: &str| -> Result<(String, String, String)> {
        let project = client.get_project(project).await?;
        let user = client.get_user(user).await?;
        Ok((project.team, user.id, user.username))
    };
    let done = |action: &str, team: &str, id: &str, text: String| {
        Output::new(
            json!({"action": action, "team_id": team, "user_id": id}),
            text,
        )
    };
    match command {
        TeamCommand::List { project } => {
            Ok(members_output(&client.project_members(&project).await?))
        }
        TeamCommand::Add { project, user } => {
            let (team, id, name) = resolve(&project, &user).await?;
            client.add_team_member(&team, &id).await?;
            let text = format!("Invited {name}. They have to accept the invitation.");
            Ok(done("invited", &team, &id, text))
        }
        TeamCommand::Join { project } => {
            let project = client.get_project(&project).await?;
            client.join_team(&project.team).await?;
            Ok(Output::new(
                json!({"action": "joined", "team_id": project.team}),
                format!("Joined the team of {}.", project.title),
            ))
        }
        TeamCommand::Edit {
            project,
            user,
            role,
            permissions,
            payouts_split,
            ordering,
        } => {
            let edit = TeamMemberEdit {
                role,
                permissions: parse_permissions(&permissions)?,
                payouts_split,
                ordering,
            };
            if serde_json::to_value(&edit).is_ok_and(|v| v == json!({})) {
                return Err(CliError::new(Kind::Usage, "nothing to change")
                    .hint("Use --role, --permissions, --payouts-split or --ordering."));
            }
            let (team, id, name) = resolve(&project, &user).await?;
            client.edit_team_member(&team, &id, &edit).await?;
            Ok(done("edited", &team, &id, format!("Updated {name}.")))
        }
        TeamCommand::Remove { project, user } => {
            let (team, id, name) = resolve(&project, &user).await?;
            ctx.confirm(&format!("Remove {name} from the team of '{project}'?"))?;
            client.remove_team_member(&team, &id).await?;
            Ok(done("removed", &team, &id, format!("Removed {name}.")))
        }
        TeamCommand::Transfer { project, user } => {
            let (team, id, name) = resolve(&project, &user).await?;
            ctx.confirm(&format!(
                "Transfer ownership of '{project}' to {name}? You cannot undo this yourself."
            ))?;
            client.transfer_team(&team, &id).await?;
            let text = format!("Transferred ownership to {name}.");
            Ok(done("transferred", &team, &id, text))
        }
    }
}

fn hash_algorithm(hash: &str) -> Option<&'static str> {
    if !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hash.len() {
        40 => Some("sha1"),
        128 => Some("sha512"),
        _ => None,
    }
}

struct HashInput {
    input: String,
    hash: String,
    algorithm: &'static str,
}

/// Accepts hashes as they are and hashes everything that is an existing file.
fn hash_inputs(inputs: Vec<String>) -> Result<Vec<HashInput>> {
    let one = |input: String| {
        if let Some(algorithm) = hash_algorithm(&input) {
            let hash = input.to_ascii_lowercase();
            return Ok(HashInput {
                input,
                hash,
                algorithm,
            });
        }
        let path = Path::new(&input);
        if !path.is_file() {
            return Err(CliError::invalid(format!(
                "'{input}' is neither a file nor a SHA-1 or SHA-512 hash"
            )));
        }
        let hash = modrinthctl_api::sha512_hex(&read_file(path)?);
        Ok(HashInput {
            input,
            hash,
            algorithm: "sha512",
        })
    };
    inputs.into_iter().map(one).collect()
}

fn hash_output(inputs: Vec<HashInput>, found: &BTreeMap<String, Version>) -> Output {
    let mut rows = Vec::new();
    let mut items = Vec::new();
    let mut ids = Vec::new();
    for item in &inputs {
        let version = found.get(&item.hash);
        rows.push(match version {
            Some(v) => vec![
                item.input.clone(),
                v.project_id.clone(),
                v.id.clone(),
                v.name.clone(),
            ],
            None => vec![
                item.input.clone(),
                "-".into(),
                "-".into(),
                "not found".into(),
            ],
        });
        ids.extend(version.map(|v| v.id.clone()));
        items.push(json!({
            "input": item.input,
            "algorithm": item.algorithm,
            "hash": item.hash,
            "version": version,
        }));
    }
    let text = table(&["FILE", "PROJECT ID", "VERSION ID", "NAME"], rows);
    Output::list(&items, items.len() as u64, ids, text)
}

pub async fn file(ctx: &Ctx, command: FileCommand) -> Result<Output> {
    let hashes_of = |inputs: &[HashInput], algorithm: &str| -> Vec<String> {
        let matching = inputs.iter().filter(|i| i.algorithm == algorithm);
        matching.map(|i| i.hash.clone()).collect()
    };
    let mut found = BTreeMap::new();
    match command {
        FileCommand::Lookup { files } => {
            let inputs = hash_inputs(files)?;
            for algorithm in ["sha1", "sha512"] {
                let hashes = hashes_of(&inputs, algorithm);
                if !hashes.is_empty() {
                    found.extend(ctx.client.versions_from_hashes(algorithm, &hashes).await?);
                }
            }
            Ok(hash_output(inputs, &found))
        }
        FileCommand::Latest {
            files,
            loaders,
            game_versions,
            channels,
        } => {
            let inputs = hash_inputs(files)?;
            for algorithm in ["sha1", "sha512"] {
                let hashes = hashes_of(&inputs, algorithm);
                if !hashes.is_empty() {
                    let request = ctx.client.latest_versions_from_hashes(
                        algorithm,
                        &hashes,
                        &loaders,
                        &game_versions,
                        &channels,
                    );
                    found.extend(request.await?);
                }
            }
            Ok(hash_output(inputs, &found))
        }
        FileCommand::Delete { hash, version_id } => {
            let algorithm = hash_algorithm(&hash)
                .ok_or_else(|| CliError::invalid("expected a SHA-1 or SHA-512 hash"))?;
            ctx.confirm(&format!("Permanently delete the file with hash {hash}?"))?;
            ctx.client
                .delete_file(algorithm, &hash, version_id.as_deref())
                .await?;
            Ok(Output::new(
                json!({"deleted": true, "hash": hash, "algorithm": algorithm, "version_id": version_id}),
                "Deleted the file.",
            ))
        }
    }
}

pub async fn tag(ctx: &Ctx, command: TagCommand) -> Result<Output> {
    let named = |tags: Vec<NamedTag>| {
        let rows = tags.iter().map(|t| vec![t.short.clone(), t.name.clone()]);
        let text = table(&["ID", "NAME"], rows.collect());
        let ids = tags.iter().map(|t| t.short.as_str());
        Output::list(&tags, tags.len() as u64, ids, text)
    };
    match command {
        TagCommand::Categories { project_type } => {
            let mut tags = ctx.client.categories().await?;
            tags.retain(|t| project_type.as_ref().is_none_or(|p| t.project_type == *p));
            let rows = tags
                .iter()
                .map(|t| vec![t.name.clone(), t.project_type.clone(), t.header.clone()]);
            let text = table(&["NAME", "PROJECT TYPE", "GROUP"], rows.collect());
            let ids = tags.iter().map(|t| t.name.as_str());
            Ok(Output::list(&tags, tags.len() as u64, ids, text))
        }
        TagCommand::Loaders { project_type } => {
            let mut tags = ctx.client.loaders().await?;
            tags.retain(|t| {
                let supported = &t.supported_project_types;
                project_type.as_ref().is_none_or(|p| supported.contains(p))
            });
            let rows = tags
                .iter()
                .map(|t| vec![t.name.clone(), t.supported_project_types.join(", ")]);
            let text = table(&["NAME", "PROJECT TYPES"], rows.collect());
            let ids = tags.iter().map(|t| t.name.as_str());
            Ok(Output::list(&tags, tags.len() as u64, ids, text))
        }
        TagCommand::GameVersions {
            version_type,
            major,
        } => {
            let mut tags = ctx.client.game_versions().await?;
            tags.retain(|t| version_type.as_ref().is_none_or(|v| t.version_type == *v));
            tags.retain(|t| t.major || !major);
            let rows = tags.iter().map(|t| {
                vec![
                    t.version.clone(),
                    t.version_type.clone(),
                    t.date.chars().take(10).collect(),
                ]
            });
            let text = table(&["VERSION", "TYPE", "RELEASED"], rows.collect());
            let ids = tags.iter().map(|t| t.version.as_str());
            Ok(Output::list(&tags, tags.len() as u64, ids, text))
        }
        TagCommand::Licenses => Ok(named(ctx.client.licenses().await?)),
        TagCommand::License { id } => {
            let license = ctx.client.license(&id).await?;
            let text = format!("{}\n\n{}", license.title, license.body);
            Ok(Output::new(
                json!({"id": id, "title": license.title, "body": license.body}),
                text,
            )
            .quiet([id]))
        }
        TagCommand::DonationPlatforms => Ok(named(ctx.client.donation_platforms().await?)),
        TagCommand::ProjectTypes => {
            let types = ctx.client.project_types().await?;
            let text = types.join("\n");
            Ok(Output::list(
                &types,
                types.len() as u64,
                types.clone(),
                text,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_round_trip() {
        let parse = |v: &[&str]| {
            let values: Vec<_> = v.iter().map(|s| s.to_string()).collect();
            parse_permissions(&values)
        };
        assert_eq!(parse(&[]).unwrap(), None);
        assert_eq!(parse(&["all"]).unwrap(), Some(1023));
        assert_eq!(parse(&["none"]).unwrap(), Some(0));
        assert_eq!(parse(&["5"]).unwrap(), Some(5));
        assert_eq!(parse(&["upload_version", "edit_details"]).unwrap(), Some(5));
        assert_eq!(permission_names(5), ["upload_version", "edit_details"]);
        assert!(parse(&["root"]).is_err());
        assert!(parse(&["1024"]).is_err());
    }

    #[test]
    fn hash_algorithm_follows_length() {
        assert_eq!(hash_algorithm(&"a".repeat(40)), Some("sha1"));
        assert_eq!(hash_algorithm(&"F".repeat(128)), Some("sha512"));
        assert_eq!(hash_algorithm(&"g".repeat(40)), None);
        assert_eq!(hash_algorithm("abc"), None);
    }
}
