//! Command-line definition. Help texts here are also the source of docs/commands.md.

use clap::builder::PossibleValuesParser;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

pub const CHANNELS: &[&str] = &["release", "beta", "alpha"];
pub const VERSION_STATUSES: &[&str] = &["listed", "archived", "draft", "unlisted"];
pub const REQUESTED_STATUSES: &[&str] = &["approved", "archived", "unlisted", "private", "draft"];
/// Statuses of the edit endpoint, without `unknown`, which is only a fallback in responses.
pub const PROJECT_STATUSES: &[&str] = &[
    "approved",
    "archived",
    "rejected",
    "draft",
    "unlisted",
    "processing",
    "withheld",
    "scheduled",
    "private",
];
pub const SIDES: &[&str] = &["required", "optional", "unsupported"];
pub const DEPENDENCY_TYPES: &[&str] = &["required", "optional", "incompatible", "embedded"];
pub const ENVIRONMENTS: &[&str] = &[
    "client_and_server",
    "client_only",
    "client_only_server_optional",
    "singleplayer_only",
    "server_only",
    "server_only_client_optional",
    "dedicated_server_only",
    "client_or_server",
    "client_or_server_prefers_both",
];
pub const FILE_TYPES: &[&str] = &[
    "required-resource-pack",
    "optional-resource-pack",
    "sources-jar",
    "dev-jar",
    "javadoc-jar",
    "signature",
    "unknown",
];
const CLEARABLE: &[&str] = &[
    "source-url",
    "issues-url",
    "wiki-url",
    "discord-url",
    "license-url",
    "donations",
    "requested-status",
];

fn one_of(values: &'static [&'static str]) -> PossibleValuesParser {
    PossibleValuesParser::new(values)
}

/// Unofficial command-line interface for Modrinth.
///
/// Not affiliated with or endorsed by Modrinth.
#[derive(Parser, Debug)]
#[command(name = "modrinthctl", version, max_term_width = 100)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Args, Debug)]
#[command(next_help_heading = "Global options")]
pub struct Global {
    /// Print one JSON document to stdout, for errors too
    #[arg(long, global = true)]
    pub json: bool,
    /// Print only IDs or URLs, and no warnings
    #[arg(long, short, global = true, conflicts_with = "verbose")]
    pub quiet: bool,
    /// Log HTTP requests to stderr. Tokens are never logged
    #[arg(long, short, global = true)]
    pub verbose: bool,
    /// Check everything and show the requests that would be sent, without changing anything
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// Confirm destructive actions
    #[arg(long, short, global = true)]
    pub yes: bool,
    /// Never prompt; fail if input would be needed
    #[arg(long, global = true)]
    pub no_interactive: bool,
    /// API base URL, for example https://staging-api.modrinth.com/v2
    #[arg(long, global = true, env = "MODRINTH_API_URL", value_name = "URL", default_value = modrinthctl_api::PRODUCTION_URL)]
    pub api_url: String,
    /// Time limit for ordinary requests, in seconds
    #[arg(long, global = true, value_name = "SECONDS", default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..))]
    pub timeout: u64,
    /// Time limit for uploads and downloads, in seconds
    #[arg(long, global = true, value_name = "SECONDS", default_value_t = 600, value_parser = clap::value_parser!(u64).range(1..))]
    pub transfer_timeout: u64,
    /// Retries for requests that are safe to repeat
    #[arg(long, global = true, value_name = "COUNT", default_value_t = 3, value_parser = clap::value_parser!(u32).range(..=10))]
    pub retries: u32,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Manage the stored access token
    #[command(subcommand)]
    Auth(AuthCommand),
    /// Manage projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Manage and publish versions
    #[command(subcommand)]
    Version(VersionCommand),
    /// Manage gallery images
    #[command(subcommand)]
    Gallery(GalleryCommand),
    /// Manage project team members
    #[command(subcommand)]
    Team(TeamCommand),
    /// Show user profiles
    #[command(subcommand)]
    User(UserCommand),
    /// Look up version files by hash
    #[command(subcommand)]
    File(FileCommand),
    /// List the metadata values Modrinth accepts
    #[command(subcommand)]
    Tag(TagCommand),
    /// Create a modrinth.toml file
    Init(InitArgs),
    /// Check a modrinth.toml file against the API without publishing
    Validate(ValidateArgs),
    /// Inspect the configuration file
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Print a shell completion script
    Completions {
        /// Shell to generate the script for
        shell: clap_complete::Shell,
    },
}

#[derive(Subcommand, Debug)]
pub enum AuthCommand {
    /// Check a personal access token and save it in the system credential store
    Login {
        /// Read the token from stdin instead of prompting
        #[arg(long)]
        with_token: bool,
        /// Save the token without checking it. Needed for tokens without the USER_READ scope
        #[arg(long)]
        no_verify: bool,
    },
    /// Remove the saved token from the system credential store
    Logout,
    /// Show which token is used and whether it is valid
    Status,
}

#[derive(Subcommand, Debug)]
pub enum ProjectCommand {
    /// List your projects, or those of another user
    List {
        /// Username or user ID. Default: the owner of the token
        #[arg(long)]
        user: Option<String>,
    },
    /// Search public projects
    Search(SearchArgs),
    /// Show a project
    Get {
        /// Project ID or slug
        project: String,
    },
    /// Create a draft project
    Create(Box<ProjectCreateArgs>),
    /// Change project properties. Only the given options are changed
    Edit(Box<ProjectEditArgs>),
    /// Permanently delete a project
    Delete {
        /// Project ID or slug
        project: String,
    },
    /// List the projects and versions a project depends on
    Dependencies {
        /// Project ID or slug
        project: String,
    },
    /// Schedule the release of a project
    Schedule {
        /// Project ID or slug
        project: String,
        #[command(flatten)]
        schedule: ProjectSchedule,
    },
}

#[derive(Args, Debug)]
pub struct ProjectSchedule {
    /// Release time in ISO 8601 format, for example 2030-01-31T18:00:00Z
    #[arg(long)]
    pub time: String,
    /// Status the project gets at that time
    #[arg(long, default_value = "approved", value_parser = one_of(REQUESTED_STATUSES))]
    pub status: String,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Text to search for
    pub query: Option<String>,
    /// Project types; several values match any of them
    #[arg(long = "type", value_name = "TYPE", value_delimiter = ',')]
    pub project_types: Vec<String>,
    /// Categories; projects must have all of them
    #[arg(long, value_delimiter = ',')]
    pub categories: Vec<String>,
    /// Mod loaders; several values match any of them
    #[arg(long, value_delimiter = ',')]
    pub loaders: Vec<String>,
    /// Game versions; several values match any of them
    #[arg(long, value_delimiter = ',')]
    pub game_versions: Vec<String>,
    /// License IDs; several values match any of them
    #[arg(long, value_delimiter = ',')]
    pub licenses: Vec<String>,
    /// Environments; several values match any of them
    #[arg(long, value_delimiter = ',', value_parser = one_of(ENVIRONMENTS))]
    pub environments: Vec<String>,
    /// Additional facets as documented by Modrinth, for example '[["downloads>=1000"]]'
    #[arg(long, value_name = "JSON")]
    pub facets: Option<String>,
    /// Sort order
    #[arg(long, default_value = "relevance", value_parser = one_of(&["relevance", "downloads", "follows", "newest", "updated"]))]
    pub sort: String,
    /// Maximum number of results. More than 100 are fetched in several pages
    #[arg(long, default_value_t = 10)]
    pub limit: u64,
    /// Number of results to skip
    #[arg(long, default_value_t = 0)]
    pub offset: u64,
}

#[derive(Args, Debug)]
pub struct ProjectCreateArgs {
    /// URL slug: 3 to 64 letters, digits or any of !@$()`.+,"-'_
    #[arg(long)]
    pub slug: String,
    /// Project name
    #[arg(long)]
    pub name: String,
    /// Short summary
    #[arg(long, allow_hyphen_values = true)]
    pub summary: String,
    /// Long description in Markdown
    #[arg(long, allow_hyphen_values = true, conflicts_with = "description_file")]
    pub description: Option<String>,
    /// Read the long description from a file, or from stdin with '-'
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Project type. The API only distinguishes these two; other types follow from the loaders of
    /// the uploaded versions
    #[arg(long = "type", value_name = "TYPE", default_value = "mod", value_parser = one_of(&["mod", "modpack"]))]
    pub project_type: String,
    /// Featured categories
    #[arg(long, value_delimiter = ',')]
    pub categories: Vec<String>,
    /// Additional categories
    #[arg(long, value_delimiter = ',')]
    pub additional_categories: Vec<String>,
    /// SPDX license ID, or a LicenseRef- ID for custom licenses
    #[arg(long, value_name = "ID")]
    pub license: String,
    /// License URL
    #[arg(long, value_name = "URL")]
    pub license_url: Option<String>,
    /// Client support
    #[arg(long, value_name = "SUPPORT", value_parser = one_of(SIDES))]
    pub client_side: String,
    /// Server support
    #[arg(long, value_name = "SUPPORT", value_parser = one_of(SIDES))]
    pub server_side: String,
    /// Icon image, at most 256 KiB
    #[arg(long, value_name = "PATH")]
    pub icon: Option<PathBuf>,
    #[command(flatten)]
    pub links: Links,
    /// Visibility after approval
    #[arg(long, value_name = "STATUS", value_parser = one_of(REQUESTED_STATUSES))]
    pub requested_status: Option<String>,
}

#[derive(Args, Debug)]
pub struct Links {
    /// Source code URL
    #[arg(long, value_name = "URL")]
    pub source_url: Option<String>,
    /// Issue tracker URL
    #[arg(long, value_name = "URL")]
    pub issues_url: Option<String>,
    /// Wiki URL
    #[arg(long, value_name = "URL")]
    pub wiki_url: Option<String>,
    /// Discord invite URL
    #[arg(long, value_name = "URL")]
    pub discord_url: Option<String>,
    /// Donation link, for example ko-fi=https://ko-fi.com/me. Repeatable; replaces existing links
    #[arg(long = "donation", value_name = "PLATFORM=URL")]
    pub donations: Vec<String>,
}

#[derive(Args, Debug)]
pub struct ProjectEditArgs {
    /// Project ID or slug
    pub project: String,
    /// New URL slug
    #[arg(long)]
    pub slug: Option<String>,
    /// New project name
    #[arg(long)]
    pub name: Option<String>,
    /// New short summary
    #[arg(long, allow_hyphen_values = true)]
    pub summary: Option<String>,
    /// New long description in Markdown
    #[arg(long, allow_hyphen_values = true, conflicts_with = "description_file")]
    pub description: Option<String>,
    /// Read the long description from a file, or from stdin with '-'
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Replace the featured categories
    #[arg(long, value_delimiter = ',')]
    pub categories: Option<Vec<String>>,
    /// Replace the additional categories
    #[arg(long, value_delimiter = ',')]
    pub additional_categories: Option<Vec<String>>,
    /// SPDX license ID, or a LicenseRef- ID for custom licenses
    #[arg(long, value_name = "ID")]
    pub license: Option<String>,
    /// License URL
    #[arg(long, value_name = "URL")]
    pub license_url: Option<String>,
    /// Client support. Modrinth applies it to the existing versions
    #[arg(long, value_name = "SUPPORT", value_parser = one_of(SIDES))]
    pub client_side: Option<String>,
    /// Server support. Modrinth applies it to the existing versions
    #[arg(long, value_name = "SUPPORT", value_parser = one_of(SIDES))]
    pub server_side: Option<String>,
    /// New status. Use 'processing' to submit a draft for review
    #[arg(long, value_parser = one_of(PROJECT_STATUSES))]
    pub status: Option<String>,
    /// Visibility after approval
    #[arg(long, value_name = "STATUS", value_parser = one_of(REQUESTED_STATUSES))]
    pub requested_status: Option<String>,
    /// New icon image, at most 256 KiB
    #[arg(long, value_name = "PATH", conflicts_with = "remove_icon")]
    pub icon: Option<PathBuf>,
    /// Remove the icon
    #[arg(long)]
    pub remove_icon: bool,
    #[command(flatten)]
    pub links: Links,
    /// Fields to clear
    #[arg(long, value_name = "FIELD", value_delimiter = ',', value_parser = one_of(CLEARABLE))]
    pub clear: Vec<String>,
}

/// A version given by ID, or by number together with its project.
#[derive(Args, Debug)]
pub struct VersionRef {
    /// Version ID, or a version number if --project is given
    pub version: String,
    /// Project the version belongs to; allows version numbers
    #[arg(long, value_name = "PROJECT")]
    pub project: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum VersionCommand {
    /// List the versions of a project, newest first
    List {
        /// Project ID or slug
        project: String,
        /// Only versions for any of these loaders
        #[arg(long, value_delimiter = ',')]
        loaders: Vec<String>,
        /// Only versions for any of these game versions
        #[arg(long, value_delimiter = ',')]
        game_versions: Vec<String>,
        /// Only versions of this channel
        #[arg(long, value_parser = one_of(CHANNELS))]
        channel: Option<String>,
        /// Only featured versions, or only others with --featured=false
        #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
        featured: Option<bool>,
        /// Include changelogs in the JSON output
        #[arg(long)]
        changelogs: bool,
        /// Maximum number of versions to show
        #[arg(long)]
        limit: Option<usize>,
        /// Number of versions to skip
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Show a version
    Get {
        #[command(flatten)]
        version: VersionRef,
    },
    /// Publish a new version
    Publish(Box<PublishArgs>),
    /// Change a version. Only the given options are changed
    Edit(Box<VersionEditArgs>),
    /// Permanently delete a version
    Delete {
        #[command(flatten)]
        version: VersionRef,
    },
    /// Download files of a version and verify their SHA-512 hashes
    Download {
        #[command(flatten)]
        version: VersionRef,
        /// Directory to save to
        #[arg(long, short, value_name = "DIR", default_value = ".")]
        output: PathBuf,
        /// Download the file with this name instead of the primary file. Repeatable
        #[arg(long, value_name = "NAME", conflicts_with = "all")]
        file: Vec<String>,
        /// Download all files
        #[arg(long)]
        all: bool,
        /// Overwrite existing files
        #[arg(long)]
        force: bool,
    },
    /// Schedule the release of a version
    Schedule {
        #[command(flatten)]
        version: VersionRef,
        /// Release time in ISO 8601 format, for example 2030-01-31T18:00:00Z
        #[arg(long)]
        time: String,
        /// Status the version gets at that time, as documented for the schedule endpoint
        #[arg(long, default_value = "approved", value_parser = one_of(REQUESTED_STATUSES))]
        status: String,
    },
}

#[derive(Args, Debug)]
pub struct PublishArgs {
    /// Project ID or slug. Default: the project in the configuration file
    pub project: Option<String>,
    /// Configuration file. Options override its values. Without PROJECT, ./modrinth.toml is used
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Version name. Default: the version number
    #[arg(long)]
    pub name: Option<String>,
    /// Version number
    #[arg(long = "version", value_name = "NUMBER")]
    pub number: Option<String>,
    /// File to upload. Repeatable; the first one is the primary file
    #[arg(long = "file", value_name = "PATH")]
    pub files: Vec<PathBuf>,
    /// Additional file with a type, for example sources-jar=build/mod-sources.jar. Repeatable
    #[arg(long = "additional-file", value_name = "TYPE=PATH")]
    pub additional_files: Vec<String>,
    /// Which --file is the primary one, by path or name
    #[arg(long, value_name = "PATH")]
    pub primary_file: Option<PathBuf>,
    /// Supported game versions
    #[arg(long, value_delimiter = ',')]
    pub game_versions: Vec<String>,
    /// Supported loaders. Use 'minecraft' for resource packs
    #[arg(long, value_delimiter = ',')]
    pub loaders: Vec<String>,
    /// Release channel. Default: release
    #[arg(long, value_parser = one_of(CHANNELS))]
    pub channel: Option<String>,
    /// Changelog in Markdown
    #[arg(long, allow_hyphen_values = true, conflicts_with = "changelog_file")]
    pub changelog: Option<String>,
    /// Read the changelog from a file, or from stdin with '-'
    #[arg(long, value_name = "PATH")]
    pub changelog_file: Option<PathBuf>,
    /// Dependency as [TYPE:]PROJECT[@VERSION]. TYPE is required, optional, incompatible or
    /// embedded. Repeatable
    #[arg(long = "dependency", value_name = "SPEC")]
    pub dependencies: Vec<String>,
    /// Feature the version on the project page
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub featured: Option<bool>,
    /// Version status. Default: listed
    #[arg(long, value_parser = one_of(VERSION_STATUSES))]
    pub status: Option<String>,
    /// Environment the version supports
    #[arg(long, value_parser = one_of(ENVIRONMENTS))]
    pub environment: Option<String>,
    /// Publish even if a version with this number, loader and game version exists
    #[arg(long)]
    pub allow_duplicate: bool,
}

#[derive(Args, Debug)]
pub struct VersionEditArgs {
    #[command(flatten)]
    pub version: VersionRef,
    /// New version name
    #[arg(long)]
    pub name: Option<String>,
    /// New version number
    #[arg(long = "number", value_name = "NUMBER")]
    pub number: Option<String>,
    /// Replace the game versions
    #[arg(long, value_delimiter = ',')]
    pub game_versions: Vec<String>,
    /// Replace the loaders
    #[arg(long, value_delimiter = ',')]
    pub loaders: Vec<String>,
    /// New release channel
    #[arg(long, value_parser = one_of(CHANNELS))]
    pub channel: Option<String>,
    /// New changelog in Markdown
    #[arg(long, allow_hyphen_values = true, conflicts_with = "changelog_file")]
    pub changelog: Option<String>,
    /// Read the changelog from a file, or from stdin with '-'
    #[arg(long, value_name = "PATH")]
    pub changelog_file: Option<PathBuf>,
    /// Replace the dependencies, as [TYPE:]PROJECT[@VERSION]. Repeatable
    #[arg(
        long = "dependency",
        value_name = "SPEC",
        conflicts_with = "clear_dependencies"
    )]
    pub dependencies: Vec<String>,
    /// Remove all dependencies
    #[arg(long)]
    pub clear_dependencies: bool,
    /// Feature the version, or stop with --featured=false
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub featured: Option<bool>,
    /// New version status
    #[arg(long, value_parser = one_of(VERSION_STATUSES))]
    pub status: Option<String>,
    /// Upload another file to the version. Repeatable
    #[arg(long = "add-file", value_name = "PATH")]
    pub add_files: Vec<PathBuf>,
    /// Make this file the primary one, by name or hash
    #[arg(long, value_name = "FILE")]
    pub primary_file: Option<String>,
    /// Set the type of a file, by name or hash, for example sources-jar=mod-sources.jar. Use
    /// 'none' as the type to remove it. Repeatable
    #[arg(long = "file-type", value_name = "TYPE=FILE")]
    pub file_types: Vec<String>,
}

#[derive(Subcommand, Debug)]
pub enum GalleryCommand {
    /// List gallery images in display order
    List {
        /// Project ID or slug
        project: String,
    },
    /// Upload one or more images
    Upload {
        /// Project ID or slug
        project: String,
        /// Image files, at most 5 MiB each
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Image title. Repeat it to give each file its own, in order
        #[arg(long = "title", allow_hyphen_values = true)]
        titles: Vec<String>,
        /// Image description. Repeat it to give each file its own, in order
        #[arg(long = "description", allow_hyphen_values = true)]
        descriptions: Vec<String>,
        /// Make the first uploaded image the featured one
        #[arg(long)]
        featured: bool,
        /// Position of the first uploaded image; the next ones follow. Default: after all others
        #[arg(long, allow_hyphen_values = true)]
        ordering: Option<i64>,
    },
    /// Change the details of an image
    Edit {
        /// Project ID or slug
        project: String,
        /// Image URL, or its number in 'gallery list'
        #[arg(long)]
        image: String,
        /// New title
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        /// New description
        #[arg(long, allow_hyphen_values = true)]
        description: Option<String>,
        /// Make this the featured image, or stop with --featured=false
        #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
        featured: Option<bool>,
        /// New ordering value. Images are sorted by it, then by title
        #[arg(long, allow_hyphen_values = true)]
        ordering: Option<i64>,
    },
    /// Permanently delete images
    Delete {
        /// Project ID or slug
        project: String,
        /// Image URL, or its number in 'gallery list'. Repeatable
        #[arg(long = "image", required = true, value_name = "IMAGE")]
        images: Vec<String>,
    },
    /// Change the order of images
    Reorder {
        /// Project ID or slug
        project: String,
        /// Image URLs or numbers in the wanted order, for example 3,1,2. Images left out follow in
        /// their current order
        #[arg(long, required = true, value_delimiter = ',', value_name = "IMAGES")]
        order: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TeamCommand {
    /// List the members of a project
    List {
        /// Project ID or slug
        project: String,
    },
    /// Invite a user to the project team
    Add {
        /// Project ID or slug
        project: String,
        /// Username or user ID
        user: String,
    },
    /// Accept an invitation to a project team
    Join {
        /// Project ID or slug
        project: String,
    },
    /// Change a team member
    Edit {
        /// Project ID or slug
        project: String,
        /// Username or user ID
        user: String,
        /// Role name shown on the project page
        #[arg(long)]
        role: Option<String>,
        /// Replace the permissions: names, 'all', 'none', or the bitfield as a number. Names are
        /// upload_version, delete_version, edit_details, edit_body, manage_invites, remove_member,
        /// edit_member, delete_project, view_analytics and view_payouts
        #[arg(long, value_delimiter = ',')]
        permissions: Vec<String>,
        /// Payout share relative to the other members
        #[arg(long)]
        payouts_split: Option<u32>,
        /// Position in the member list
        #[arg(long, allow_hyphen_values = true)]
        ordering: Option<i64>,
    },
    /// Remove a team member
    Remove {
        /// Project ID or slug
        project: String,
        /// Username or user ID
        user: String,
    },
    /// Transfer project ownership to another member
    Transfer {
        /// Project ID or slug
        project: String,
        /// Username or user ID of the new owner
        user: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum UserCommand {
    /// Show a user profile
    Get {
        /// Username or user ID. Default: the owner of the token
        user: Option<String>,
    },
    /// List the projects of a user
    Projects {
        /// Username or user ID. Default: the owner of the token
        user: Option<String>,
    },
    /// List the projects you follow
    Follows,
}

#[derive(Subcommand, Debug)]
pub enum FileCommand {
    /// Find the versions that contain the given files
    Lookup {
        /// SHA-1 or SHA-512 hashes, or paths of local files to hash
        #[arg(required = true, value_name = "HASH_OR_PATH")]
        files: Vec<String>,
    },
    /// Find the latest compatible version for the given files
    Latest {
        /// SHA-1 or SHA-512 hashes, or paths of local files to hash
        #[arg(required = true, value_name = "HASH_OR_PATH")]
        files: Vec<String>,
        /// Compatible loaders
        #[arg(long, required = true, value_delimiter = ',')]
        loaders: Vec<String>,
        /// Compatible game versions
        #[arg(long, required = true, value_delimiter = ',')]
        game_versions: Vec<String>,
        /// Only versions of these channels
        #[arg(long, value_delimiter = ',', value_parser = one_of(CHANNELS))]
        channels: Vec<String>,
    },
    /// Permanently delete a file from a version
    Delete {
        /// SHA-1 or SHA-512 hash of the file
        hash: String,
        /// Version to delete it from, if several contain the file
        #[arg(long, value_name = "ID")]
        version_id: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TagCommand {
    /// List categories
    Categories {
        /// Only categories for this project type
        #[arg(long = "type", value_name = "TYPE")]
        project_type: Option<String>,
    },
    /// List mod loaders
    Loaders {
        /// Only loaders for this project type
        #[arg(long = "type", value_name = "TYPE")]
        project_type: Option<String>,
    },
    /// List Minecraft versions, newest first
    GameVersions {
        /// Only versions of this type
        #[arg(long = "type", value_name = "TYPE", value_parser = one_of(&["release", "snapshot", "alpha", "beta"]))]
        version_type: Option<String>,
        /// Only major versions
        #[arg(long)]
        major: bool,
    },
    /// List licenses. Modrinth marks this list as deprecated; any SPDX ID is accepted
    Licenses,
    /// Show the text of a license
    License {
        /// SPDX license ID
        id: String,
    },
    /// List donation platforms
    DonationPlatforms,
    /// List project types
    ProjectTypes,
}

#[derive(Args, Debug)]
pub struct InitArgs {
    /// Project ID or slug. Default: ask, or use the directory name
    #[arg(long)]
    pub project: Option<String>,
    /// Version number
    #[arg(long = "version", value_name = "NUMBER", default_value = "1.0.0")]
    pub number: String,
    /// Release channel
    #[arg(long, default_value = "release", value_parser = one_of(CHANNELS))]
    pub channel: String,
    /// Supported game versions
    #[arg(long, value_delimiter = ',')]
    pub game_versions: Vec<String>,
    /// Supported loaders
    #[arg(long, value_delimiter = ',')]
    pub loaders: Vec<String>,
    /// Files to upload. Repeatable
    #[arg(long = "file", value_name = "PATH")]
    pub files: Vec<String>,
    /// Where to write the file
    #[arg(long, value_name = "PATH", default_value = "modrinth.toml")]
    pub config: PathBuf,
    /// Overwrite an existing file
    #[arg(long)]
    pub force: bool,
}

#[derive(Args, Debug)]
pub struct ValidateArgs {
    /// Configuration file
    #[arg(long, value_name = "PATH", default_value = "modrinth.toml")]
    pub config: PathBuf,
    /// Skip checks that need the API
    #[arg(long)]
    pub offline: bool,
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Show the configuration with defaults applied and paths resolved
    Show {
        /// Configuration file
        #[arg(long, value_name = "PATH", default_value = "modrinth.toml")]
        config: PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::{Arg, Command, CommandFactory};

    fn text(value: Option<&clap::builder::StyledStr>) -> String {
        value.map(ToString::to_string).unwrap_or_default()
    }

    fn argument(arg: &Arg) -> String {
        let value = arg
            .get_value_names()
            .filter(|_| arg.get_action().takes_values())
            .map(|names| names.join(" "));
        let mut name = match (arg.get_long(), &value) {
            (Some(long), Some(value)) => format!("--{long} <{value}>"),
            (Some(long), None) => format!("--{long}"),
            (None, value) => format!("<{}>", value.clone().unwrap_or_default()),
        };
        if let Some(short) = arg.get_short() {
            name = format!("-{short}, {name}");
        }
        let mut line = format!("- `{name}`");
        if arg.is_required_set() {
            line += " (required)";
        }
        line += &format!(": {}.", text(arg.get_help()).trim_end_matches('.'));
        let values = arg.get_possible_values();
        if arg.get_action().takes_values() && !values.is_empty() {
            let names: Vec<_> = values
                .iter()
                .map(|v| format!("`{}`", v.get_name()))
                .collect();
            line += &format!(" Values: {}.", names.join(", "));
        }
        if let [default] = arg.get_default_values() {
            line += &format!(" Default: `{}`.", default.to_string_lossy());
        }
        if let Some(env) = arg.get_env() {
            line += &format!(" Environment: `{}`.", env.to_string_lossy());
        }
        if arg.get_value_delimiter().is_some() {
            line += " Comma-separated.";
        }
        line + "\n"
    }

    fn describe(command: &Command, path: &str, out: &mut String) {
        for sub in command.get_subcommands() {
            let path = format!("{path} {}", sub.get_name());
            let level = if sub.has_subcommands() { "##" } else { "###" };
            *out += &format!("\n{level} {path}\n\n{}.\n", text(sub.get_about()));
            let arguments: String = sub.get_arguments().map(argument).collect();
            if !arguments.is_empty() {
                *out += &format!("\n{arguments}");
            }
            describe(sub, &path, out);
        }
    }

    /// Keeps docs/commands.md complete. Run with UPDATE_DOCS=1 to rewrite it.
    #[test]
    fn command_reference_is_current() {
        let command = Cli::command();
        let mut out = String::from(
            "# Command reference\n\nThis file is generated from the command definitions. To update \
             it, run the tests with `UPDATE_DOCS=1`.\n\n## Global options\n\nThese work with every \
             command.\n\n",
        );
        out.extend(command.get_arguments().map(argument));
        describe(&command, "modrinthctl", &mut out);
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/commands.md");
        if std::env::var_os("UPDATE_DOCS").is_some() {
            std::fs::write(path, &out).unwrap();
        }
        let current = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            current.replace("\r\n", "\n") == out,
            "docs/commands.md is outdated; run the tests with UPDATE_DOCS=1"
        );
    }

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
