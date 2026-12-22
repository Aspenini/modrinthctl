# Command reference

This file is generated from the command definitions. To update it, run the tests with `UPDATE_DOCS=1`.

## Global options

These work with every command.

- `--json`: Print one JSON document to stdout, for errors too.
- `-q, --quiet`: Print only IDs or URLs, and no warnings.
- `-v, --verbose`: Log HTTP requests to stderr. Tokens are never logged.
- `--dry-run`: Check everything and show the requests that would be sent, without changing anything.
- `-y, --yes`: Confirm destructive actions.
- `--no-interactive`: Never prompt; fail if input would be needed.
- `--api-url <URL>`: API base URL, for example https://staging-api.modrinth.com/v2. Default: `https://api.modrinth.com/v2`. Environment: `MODRINTH_API_URL`.
- `--timeout <SECONDS>`: Time limit for ordinary requests, in seconds. Default: `30`.
- `--transfer-timeout <SECONDS>`: Time limit for uploads and downloads, in seconds. Default: `600`.
- `--retries <COUNT>`: Retries for requests that are safe to repeat. Default: `3`.

## modrinthctl auth

Manage the stored access token.

### modrinthctl auth login

Check a personal access token and save it in the system credential store.

- `--with-token`: Read the token from stdin instead of prompting.
- `--no-verify`: Save the token without checking it. Needed for tokens without the USER_READ scope.

### modrinthctl auth logout

Remove the saved token from the system credential store.

### modrinthctl auth status

Show which token is used and whether it is valid.

## modrinthctl project

Manage projects.

### modrinthctl project list

List your projects, or those of another user.

- `--user <USER>`: Username or user ID. Default: the owner of the token.

### modrinthctl project search

Search public projects.

- `<QUERY>`: Text to search for.
- `--type <TYPE>`: Project types; several values match any of them. Comma-separated.
- `--categories <CATEGORIES>`: Categories; projects must have all of them. Comma-separated.
- `--loaders <LOADERS>`: Mod loaders; several values match any of them. Comma-separated.
- `--game-versions <GAME_VERSIONS>`: Game versions; several values match any of them. Comma-separated.
- `--licenses <LICENSES>`: License IDs; several values match any of them. Comma-separated.
- `--environments <ENVIRONMENTS>`: Environments; several values match any of them. Values: `client_and_server`, `client_only`, `client_only_server_optional`, `singleplayer_only`, `server_only`, `server_only_client_optional`, `dedicated_server_only`, `client_or_server`, `client_or_server_prefers_both`. Comma-separated.
- `--facets <JSON>`: Additional facets as documented by Modrinth, for example '[["downloads>=1000"]]'.
- `--sort <SORT>`: Sort order. Values: `relevance`, `downloads`, `follows`, `newest`, `updated`. Default: `relevance`.
- `--limit <LIMIT>`: Maximum number of results. More than 100 are fetched in several pages. Default: `10`.
- `--offset <OFFSET>`: Number of results to skip. Default: `0`.

### modrinthctl project get

Show a project.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl project create

Create a draft project.

- `--slug <SLUG>` (required): URL slug: 3 to 64 letters, digits or any of !@$()`.+,"-'_.
- `--name <NAME>` (required): Project name.
- `--summary <SUMMARY>` (required): Short summary.
- `--description <DESCRIPTION>`: Long description in Markdown.
- `--description-file <PATH>`: Read the long description from a file, or from stdin with '-'.
- `--type <TYPE>`: Project type. The API only distinguishes these two; other types follow from the loaders of the uploaded versions. Values: `mod`, `modpack`. Default: `mod`.
- `--categories <CATEGORIES>`: Featured categories. Comma-separated.
- `--additional-categories <ADDITIONAL_CATEGORIES>`: Additional categories. Comma-separated.
- `--license <ID>` (required): SPDX license ID, or a LicenseRef- ID for custom licenses.
- `--license-url <URL>`: License URL.
- `--client-side <SUPPORT>` (required): Client support. Values: `required`, `optional`, `unsupported`.
- `--server-side <SUPPORT>` (required): Server support. Values: `required`, `optional`, `unsupported`.
- `--icon <PATH>`: Icon image, at most 256 KiB.
- `--source-url <URL>`: Source code URL.
- `--issues-url <URL>`: Issue tracker URL.
- `--wiki-url <URL>`: Wiki URL.
- `--discord-url <URL>`: Discord invite URL.
- `--donation <PLATFORM=URL>`: Donation link, for example ko-fi=https://ko-fi.com/me. Repeatable; replaces existing links.
- `--requested-status <STATUS>`: Visibility after approval. Values: `approved`, `archived`, `unlisted`, `private`, `draft`.

### modrinthctl project edit

Change project properties. Only the given options are changed.

- `<PROJECT>` (required): Project ID or slug.
- `--slug <SLUG>`: New URL slug.
- `--name <NAME>`: New project name.
- `--summary <SUMMARY>`: New short summary.
- `--description <DESCRIPTION>`: New long description in Markdown.
- `--description-file <PATH>`: Read the long description from a file, or from stdin with '-'.
- `--categories <CATEGORIES>`: Replace the featured categories. Comma-separated.
- `--additional-categories <ADDITIONAL_CATEGORIES>`: Replace the additional categories. Comma-separated.
- `--license <ID>`: SPDX license ID, or a LicenseRef- ID for custom licenses.
- `--license-url <URL>`: License URL.
- `--client-side <SUPPORT>`: Client support. Modrinth applies it to the existing versions. Values: `required`, `optional`, `unsupported`.
- `--server-side <SUPPORT>`: Server support. Modrinth applies it to the existing versions. Values: `required`, `optional`, `unsupported`.
- `--status <STATUS>`: New status. Use 'processing' to submit a draft for review. Values: `approved`, `archived`, `rejected`, `draft`, `unlisted`, `processing`, `withheld`, `scheduled`, `private`.
- `--requested-status <STATUS>`: Visibility after approval. Values: `approved`, `archived`, `unlisted`, `private`, `draft`.
- `--icon <PATH>`: New icon image, at most 256 KiB.
- `--remove-icon`: Remove the icon.
- `--source-url <URL>`: Source code URL.
- `--issues-url <URL>`: Issue tracker URL.
- `--wiki-url <URL>`: Wiki URL.
- `--discord-url <URL>`: Discord invite URL.
- `--donation <PLATFORM=URL>`: Donation link, for example ko-fi=https://ko-fi.com/me. Repeatable; replaces existing links.
- `--clear <FIELD>`: Fields to clear. Values: `source-url`, `issues-url`, `wiki-url`, `discord-url`, `license-url`, `donations`, `requested-status`. Comma-separated.

### modrinthctl project delete

Permanently delete a project.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl project dependencies

List the projects and versions a project depends on.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl project schedule

Schedule the release of a project.

- `<PROJECT>` (required): Project ID or slug.
- `--time <TIME>` (required): Release time in ISO 8601 format, for example 2030-01-31T18:00:00Z.
- `--status <STATUS>`: Status the project gets at that time. Values: `approved`, `archived`, `unlisted`, `private`, `draft`. Default: `approved`.

## modrinthctl version

Manage and publish versions.

### modrinthctl version list

List the versions of a project, newest first.

- `<PROJECT>` (required): Project ID or slug.
- `--loaders <LOADERS>`: Only versions for any of these loaders. Comma-separated.
- `--game-versions <GAME_VERSIONS>`: Only versions for any of these game versions. Comma-separated.
- `--channel <CHANNEL>`: Only versions of this channel. Values: `release`, `beta`, `alpha`.
- `--featured <FEATURED>`: Only featured versions, or only others with --featured=false. Values: `true`, `false`.
- `--changelogs`: Include changelogs in the JSON output.
- `--limit <LIMIT>`: Maximum number of versions to show.
- `--offset <OFFSET>`: Number of versions to skip. Default: `0`.

### modrinthctl version get

Show a version.

- `<VERSION>` (required): Version ID, or a version number if --project is given.
- `--project <PROJECT>`: Project the version belongs to; allows version numbers.

### modrinthctl version publish

Publish a new version.

- `<PROJECT>`: Project ID or slug. Default: the project in the configuration file.
- `--config <PATH>`: Configuration file. Options override its values. Without PROJECT, ./modrinth.toml is used.
- `--name <NAME>`: Version name. Default: the version number.
- `--version <NUMBER>`: Version number.
- `--file <PATH>`: File to upload. Repeatable; the first one is the primary file.
- `--additional-file <TYPE=PATH>`: Additional file with a type, for example sources-jar=build/mod-sources.jar. Repeatable.
- `--primary-file <PATH>`: Which --file is the primary one, by path or name.
- `--game-versions <GAME_VERSIONS>`: Supported game versions. Comma-separated.
- `--loaders <LOADERS>`: Supported loaders. Use 'minecraft' for resource packs. Comma-separated.
- `--channel <CHANNEL>`: Release channel. Default: release. Values: `release`, `beta`, `alpha`.
- `--changelog <CHANGELOG>`: Changelog in Markdown.
- `--changelog-file <PATH>`: Read the changelog from a file, or from stdin with '-'.
- `--dependency <SPEC>`: Dependency as [TYPE:]PROJECT[@VERSION]. TYPE is required, optional, incompatible or embedded. Repeatable.
- `--featured <FEATURED>`: Feature the version on the project page. Values: `true`, `false`.
- `--status <STATUS>`: Version status. Default: listed. Values: `listed`, `archived`, `draft`, `unlisted`.
- `--environment <ENVIRONMENT>`: Environment the version supports. Values: `client_and_server`, `client_only`, `client_only_server_optional`, `singleplayer_only`, `server_only`, `server_only_client_optional`, `dedicated_server_only`, `client_or_server`, `client_or_server_prefers_both`.
- `--allow-duplicate`: Publish even if a version with this number, loader and game version exists.

### modrinthctl version edit

Change a version. Only the given options are changed.

- `<VERSION>` (required): Version ID, or a version number if --project is given.
- `--project <PROJECT>`: Project the version belongs to; allows version numbers.
- `--name <NAME>`: New version name.
- `--number <NUMBER>`: New version number.
- `--game-versions <GAME_VERSIONS>`: Replace the game versions. Comma-separated.
- `--loaders <LOADERS>`: Replace the loaders. Comma-separated.
- `--channel <CHANNEL>`: New release channel. Values: `release`, `beta`, `alpha`.
- `--changelog <CHANGELOG>`: New changelog in Markdown.
- `--changelog-file <PATH>`: Read the changelog from a file, or from stdin with '-'.
- `--dependency <SPEC>`: Replace the dependencies, as [TYPE:]PROJECT[@VERSION]. Repeatable.
- `--clear-dependencies`: Remove all dependencies.
- `--featured <FEATURED>`: Feature the version, or stop with --featured=false. Values: `true`, `false`.
- `--status <STATUS>`: New version status. Values: `listed`, `archived`, `draft`, `unlisted`.
- `--add-file <PATH>`: Upload another file to the version. Repeatable.
- `--primary-file <FILE>`: Make this file the primary one, by name or hash.
- `--file-type <TYPE=FILE>`: Set the type of a file, by name or hash, for example sources-jar=mod-sources.jar. Use 'none' as the type to remove it. Repeatable.

### modrinthctl version delete

Permanently delete a version.

- `<VERSION>` (required): Version ID, or a version number if --project is given.
- `--project <PROJECT>`: Project the version belongs to; allows version numbers.

### modrinthctl version download

Download files of a version and verify their SHA-512 hashes.

- `<VERSION>` (required): Version ID, or a version number if --project is given.
- `--project <PROJECT>`: Project the version belongs to; allows version numbers.
- `-o, --output <DIR>`: Directory to save to. Default: `.`.
- `--file <NAME>`: Download the file with this name instead of the primary file. Repeatable.
- `--all`: Download all files.
- `--force`: Overwrite existing files.

### modrinthctl version schedule

Schedule the release of a version.

- `<VERSION>` (required): Version ID, or a version number if --project is given.
- `--project <PROJECT>`: Project the version belongs to; allows version numbers.
- `--time <TIME>` (required): Release time in ISO 8601 format, for example 2030-01-31T18:00:00Z.
- `--status <STATUS>`: Status the version gets at that time, as documented for the schedule endpoint. Values: `approved`, `archived`, `unlisted`, `private`, `draft`. Default: `approved`.

## modrinthctl gallery

Manage gallery images.

### modrinthctl gallery list

List gallery images in display order.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl gallery upload

Upload one or more images.

- `<PROJECT>` (required): Project ID or slug.
- `<FILES>` (required): Image files, at most 5 MiB each.
- `--title <TITLES>`: Image title. Repeat it to give each file its own, in order.
- `--description <DESCRIPTIONS>`: Image description. Repeat it to give each file its own, in order.
- `--featured`: Make the first uploaded image the featured one.
- `--ordering <ORDERING>`: Position of the first uploaded image; the next ones follow. Default: after all others.

### modrinthctl gallery edit

Change the details of an image.

- `<PROJECT>` (required): Project ID or slug.
- `--image <IMAGE>` (required): Image URL, or its number in 'gallery list'.
- `--title <TITLE>`: New title.
- `--description <DESCRIPTION>`: New description.
- `--featured <FEATURED>`: Make this the featured image, or stop with --featured=false. Values: `true`, `false`.
- `--ordering <ORDERING>`: New ordering value. Images are sorted by it, then by title.

### modrinthctl gallery delete

Permanently delete images.

- `<PROJECT>` (required): Project ID or slug.
- `--image <IMAGE>` (required): Image URL, or its number in 'gallery list'. Repeatable.

### modrinthctl gallery reorder

Change the order of images.

- `<PROJECT>` (required): Project ID or slug.
- `--order <IMAGES>` (required): Image URLs or numbers in the wanted order, for example 3,1,2. Images left out follow in their current order. Comma-separated.

## modrinthctl team

Manage project team members.

### modrinthctl team list

List the members of a project.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl team add

Invite a user to the project team.

- `<PROJECT>` (required): Project ID or slug.
- `<USER>` (required): Username or user ID.

### modrinthctl team join

Accept an invitation to a project team.

- `<PROJECT>` (required): Project ID or slug.

### modrinthctl team edit

Change a team member.

- `<PROJECT>` (required): Project ID or slug.
- `<USER>` (required): Username or user ID.
- `--role <ROLE>`: Role name shown on the project page.
- `--permissions <PERMISSIONS>`: Replace the permissions: names, 'all', 'none', or the bitfield as a number. Names are upload_version, delete_version, edit_details, edit_body, manage_invites, remove_member, edit_member, delete_project, view_analytics and view_payouts. Comma-separated.
- `--payouts-split <PAYOUTS_SPLIT>`: Payout share relative to the other members.
- `--ordering <ORDERING>`: Position in the member list.

### modrinthctl team remove

Remove a team member.

- `<PROJECT>` (required): Project ID or slug.
- `<USER>` (required): Username or user ID.

### modrinthctl team transfer

Transfer project ownership to another member.

- `<PROJECT>` (required): Project ID or slug.
- `<USER>` (required): Username or user ID of the new owner.

## modrinthctl user

Show user profiles.

### modrinthctl user get

Show a user profile.

- `<USER>`: Username or user ID. Default: the owner of the token.

### modrinthctl user projects

List the projects of a user.

- `<USER>`: Username or user ID. Default: the owner of the token.

### modrinthctl user follows

List the projects you follow.

## modrinthctl file

Look up version files by hash.

### modrinthctl file lookup

Find the versions that contain the given files.

- `<HASH_OR_PATH>` (required): SHA-1 or SHA-512 hashes, or paths of local files to hash.

### modrinthctl file latest

Find the latest compatible version for the given files.

- `<HASH_OR_PATH>` (required): SHA-1 or SHA-512 hashes, or paths of local files to hash.
- `--loaders <LOADERS>` (required): Compatible loaders. Comma-separated.
- `--game-versions <GAME_VERSIONS>` (required): Compatible game versions. Comma-separated.
- `--channels <CHANNELS>`: Only versions of these channels. Values: `release`, `beta`, `alpha`. Comma-separated.

### modrinthctl file delete

Permanently delete a file from a version.

- `<HASH>` (required): SHA-1 or SHA-512 hash of the file.
- `--version-id <ID>`: Version to delete it from, if several contain the file.

## modrinthctl tag

List the metadata values Modrinth accepts.

### modrinthctl tag categories

List categories.

- `--type <TYPE>`: Only categories for this project type.

### modrinthctl tag loaders

List mod loaders.

- `--type <TYPE>`: Only loaders for this project type.

### modrinthctl tag game-versions

List Minecraft versions, newest first.

- `--type <TYPE>`: Only versions of this type. Values: `release`, `snapshot`, `alpha`, `beta`.
- `--major`: Only major versions.

### modrinthctl tag licenses

List licenses. Modrinth marks this list as deprecated; any SPDX ID is accepted.

### modrinthctl tag license

Show the text of a license.

- `<ID>` (required): SPDX license ID.

### modrinthctl tag donation-platforms

List donation platforms.

### modrinthctl tag project-types

List project types.

### modrinthctl init

Create a modrinth.toml file.

- `--project <PROJECT>`: Project ID or slug. Default: ask, or use the directory name.
- `--version <NUMBER>`: Version number. Default: `1.0.0`.
- `--channel <CHANNEL>`: Release channel. Values: `release`, `beta`, `alpha`. Default: `release`.
- `--game-versions <GAME_VERSIONS>`: Supported game versions. Comma-separated.
- `--loaders <LOADERS>`: Supported loaders. Comma-separated.
- `--file <PATH>`: Files to upload. Repeatable.
- `--config <PATH>`: Where to write the file. Default: `modrinth.toml`.
- `--force`: Overwrite an existing file.

### modrinthctl validate

Check a modrinth.toml file against the API without publishing.

- `--config <PATH>`: Configuration file. Default: `modrinth.toml`.
- `--offline`: Skip checks that need the API.

## modrinthctl config

Inspect the configuration file.

### modrinthctl config show

Show the configuration with defaults applied and paths resolved.

- `--config <PATH>`: Configuration file. Default: `modrinth.toml`.

### modrinthctl completions

Print a shell completion script.

- `<SHELL>` (required): Shell to generate the script for. Values: `bash`, `elvish`, `fish`, `powershell`, `zsh`.
