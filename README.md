# modrinthctl

Manage [Modrinth](https://modrinth.com) projects, versions and galleries from the terminal, in
CI/CD pipelines, and from AI coding agents. Runs on Windows, Linux and macOS.

This is an unofficial tool. It is not affiliated with or endorsed by Modrinth.

```console
$ modrinthctl version publish kevincraft \
    --version 1.1.0 --name "KevinCraft 1.1.0" \
    --file ./dist/kevincraft.zip \
    --game-versions 1.21.1,1.21.4 --loaders minecraft \
    --changelog-file CHANGELOG.md
Published KevinCraft 1.1.0 (IIJJKKLL).
https://modrinth.com/project/AABBCCDD/version/IIJJKKLL
```

- [Command reference](docs/commands.md): every command and option
- [Automation guide](docs/automation.md): JSON output, exit codes, retries, CI and AI agents
- [API limitations](#limitations)

## Installation

With [Rust](https://rustup.rs) 1.88 or later, from a checkout of this repository:

```sh
cargo install --locked --path crates/modrinthctl
```

If the repository has published releases, you can instead download the archive for your platform,
check it against `SHA256SUMS`, and put `modrinthctl` in a directory on your `PATH`.

### Shell completion

```sh
modrinthctl completions bash > ~/.local/share/bash-completion/completions/modrinthctl
modrinthctl completions zsh > "${fpath[1]}/_modrinthctl"
modrinthctl completions fish > ~/.config/fish/completions/modrinthctl.fish
```

```powershell
modrinthctl completions powershell >> $PROFILE
```

## Authentication

Reading public data needs no token. For everything else, create a personal access token in your
[Modrinth settings](https://modrinth.com/settings/pats) and log in:

```sh
modrinthctl auth login                              # asks for the token, input is hidden
some-password-manager | modrinthctl auth login --with-token
modrinthctl auth status
```

The token is saved in Windows Credential Manager, the macOS Keychain, or the Secret Service on Linux
(GNOME Keyring, KWallet). It is never written to a file. Tokens are stored per API URL, so a
production token is not sent to another server.

In CI, or on systems without a credential store, set `MODRINTH_TOKEN` instead. It takes precedence
over a saved token. There is no command-line option for the token, because other processes and the
shell history could read it.

| Task | Token scopes |
| --- | --- |
| `auth login`, `auth status`, `project list` | `USER_READ` |
| See drafts and private projects | `PROJECT_READ`, `VERSION_READ` |
| Publish versions | `VERSION_CREATE` |
| Edit versions, add or delete files | `VERSION_WRITE` |
| Create projects | `PROJECT_CREATE` |
| Edit projects, galleries and teams | `PROJECT_WRITE` |
| Delete versions or projects | `VERSION_DELETE`, `PROJECT_DELETE` |

Without `USER_READ`, use `auth login --no-verify`. Error messages can then not tell a bad token from
a missing scope, because Modrinth gives the same answer for both.

## Usage

Projects are given by ID or slug. Versions are given by ID, or by number with `--project`. Add
`--help` to any command for its options, and `--dry-run` to see what it would send.

### Projects

```sh
modrinthctl project list
modrinthctl project search "shader" --type mod --loaders fabric --sort downloads --limit 20
modrinthctl project get kevincraft

modrinthctl project create --slug kevincraft --name KevinCraft \
  --summary "Kevin, but as blocks" --description-file README.md \
  --license MIT --client-side required --server-side unsupported \
  --icon icon.png --source-url https://github.com/me/kevincraft

modrinthctl project edit kevincraft --summary "New summary" --icon new.png --clear wiki-url
modrinthctl project edit kevincraft --status processing    # submit for review
modrinthctl project delete kevincraft
```

New projects are always drafts. Publish a version, then submit the project for review.

### Versions

```sh
modrinthctl version list kevincraft --channel release --limit 5
modrinthctl version get 1.1.0 --project kevincraft
modrinthctl version download 1.1.0 --project kevincraft --output ./downloads

modrinthctl version publish mymod --version 2.0.0 \
  --file build/libs/mymod-2.0.0.jar \
  --additional-file sources-jar=build/libs/mymod-2.0.0-sources.jar \
  --game-versions 1.21.1 --loaders fabric,quilt --channel beta \
  --dependency required:fabric-api --dependency optional:modmenu@11.0.0 \
  --featured --changelog "- Faster"

modrinthctl version edit 2.0.0 --project mymod --channel release --featured=false
modrinthctl version delete 2.0.0 --project mymod
```

Before uploading, `publish` checks the files, loaders, game versions and dependencies, and reports
all problems at once. It also refuses to publish a version number that already exists for the same
loader and game version, which makes it safe to run a CI job again. `--allow-duplicate` turns this
off.

### Gallery

```sh
modrinthctl gallery list kevincraft
modrinthctl gallery upload kevincraft one.png two.png --title "Castle" --title "Village" --featured
modrinthctl gallery edit kevincraft --image 2 --title "Town" --description "At night"
modrinthctl gallery reorder kevincraft --order 3,1,2
modrinthctl gallery delete kevincraft --image 3
```

`--image` and `--order` take the numbers shown by `gallery list`, or image URLs. Prefer URLs in
scripts, because numbers change when the gallery changes.

### Teams, users, files and tags

```sh
modrinthctl team list kevincraft
modrinthctl team add kevincraft friend
modrinthctl team edit kevincraft friend --role Artist --permissions edit_details,edit_body
modrinthctl user get
modrinthctl project dependencies kevincraft
modrinthctl file lookup mods/*.jar                 # which versions are these files?
modrinthctl file latest mods/sodium.jar --loaders fabric --game-versions 1.21.4
modrinthctl tag loaders
modrinthctl tag game-versions --type release
modrinthctl tag categories --type mod
modrinthctl tag licenses
```

## Configuration file

Keep the metadata of a project in `modrinth.toml`. `modrinthctl init` creates one.

```toml
[project]
slug = "kevincraft"                  # ID or slug

[version]
number = "1.1.0"
name = "KevinCraft 1.1.0"            # default: the number
channel = "release"                  # release, beta or alpha; default: release
game_versions = ["1.21.1", "1.21.4"]
loaders = ["minecraft"]
files = ["dist/kevincraft.zip"]      # the first one is the primary file
changelog_file = "CHANGELOG.md"      # or: changelog = "text"

# Optional
# primary_file = "dist/kevincraft.zip"
# featured = false
# status = "listed"                  # listed, archived, draft or unlisted
# environment = "client_only"
# additional_files = [{ path = "dist/sources.jar", type = "sources-jar" }]

# [[version.dependencies]]
# project = "fabric-api"
# version = "0.115.0+1.21.1"         # optional: number or ID
# type = "required"                  # required, optional, incompatible or embedded
```

```sh
modrinthctl validate                               # check it without publishing
modrinthctl config show                            # show the values that will be used
modrinthctl version publish --config modrinth.toml
modrinthctl version publish --version 1.1.1        # uses ./modrinth.toml, overrides the number
```

- Paths are relative to the configuration file.
- Command-line options override the file. A list option replaces the whole list.
- Without a project argument and `--config`, `./modrinth.toml` is used. With a project argument, the
  file is only used if you pass `--config`.
- Unknown keys are errors, so typing mistakes do not go unnoticed.

## Limitations

modrinthctl only uses endpoints from the [official API documentation](https://docs.modrinth.com/api/)
(v2). This leads to some limits:

- **Organizations** have no documented endpoints. `project get` shows the ID of the owning
  organization, but organizations cannot be listed or managed. For projects in an organization, team
  changes may have to be made on the website.
- **Project type** can only be `mod` or `modpack` at creation and cannot be edited. Modrinth derives
  resource packs, shaders, data packs and plugins from the loaders of the uploaded versions.
- **Client and server compatibility** of a project is marked as deprecated by Modrinth. An edit is
  applied to existing versions. For new versions, use `version publish --environment`. The
  environment of a single existing version cannot be edited.
- **Primary file**: the documentation lists it as editable, but Modrinth's current server code
  appears to ignore it. `version edit --primary-file` checks the result and reports an error if
  nothing changed.
- **Gallery** titles and descriptions can be changed but not cleared. The API has no bulk reorder, so
  `gallery reorder` sends one request per moved image and can stop halfway.
- **Icons and images**: the documentation also lists `svg`, `svgz` and `rgb`, but Modrinth's server
  code only recognizes `png`, `jpg`, `jpeg`, `bmp`, `gif` and `webp`.
- **Token details**: the API has no documented way to show the scopes or expiry date of a token.
- **Categories** are checked by name. Whether they fit the project type is decided by Modrinth.

Notifications, reports, moderation threads, payouts, following or unfollowing projects, bulk edits and profile
edits are documented by Modrinth but not implemented in this version.

## Rust library

The API client is a separate crate without any command-line code:

```toml
[dependencies]
modrinthctl-api = { path = "crates/modrinthctl-api" }
```

```rust
let client = modrinthctl_api::Client::builder("my-tool/1.0.0").build()?;
let project = client.get_project("sodium").await?;
```

It includes the retry rules, the dry-run mode and typed errors described in the
[automation guide](docs/automation.md).

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests run against a local mock server. They never contact Modrinth and never touch your
credential store. After changing a command, update its documentation with
`UPDATE_DOCS=1 cargo test -p modrinthctl command_reference`.

To release, set the version in `Cargo.toml` and push a matching tag such as `v0.1.0`. The
[release workflow](.github/workflows/release.yml) tests and builds all platforms and creates a draft
GitHub release for you to review.

## License

[MIT](LICENSE)
