/// `println!` for stdout that exits quietly (code 0) when the reader has gone away, e.g.
/// `rigg ls-remote | head -3`, instead of panicking. All stdout output goes through this.
macro_rules! outln {
    () => { $crate::ui::write_out(format_args!(""), true) };
    ($($arg:tt)*) => { $crate::ui::write_out(format_args!($($arg)*), true) };
}

mod cmd_adopt;
mod cmd_global;
mod cmd_install;
mod cmd_installer;
mod cmd_query;
mod cmd_setup;
mod cmd_toolchains;
mod index;
mod ops;
mod ui;

use clap::{Parser, Subcommand};
use rigg_core::Tool;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "rigg",
    version,
    about = "Manage developer toolchains per project"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Install a Node version (default: the version resolved for this directory, else lts/*)
    Install {
        /// [tool] [spec], e.g. `22`, `node 24.11`, `lts/*`, `latest`
        #[arg(num_args = 0..=2)]
        args: Vec<String>,
    },
    /// Uninstall a Node version
    Uninstall {
        /// [tool] <spec>
        #[arg(num_args = 1..=2)]
        args: Vec<String>,
        /// Remove the version even if it is the global default (the default is cleared)
        #[arg(long)]
        force: bool,
    },
    /// Pin a version for the current project (writes .node-version, or updates .nvmrc)
    Use {
        /// [tool] <spec>
        #[arg(num_args = 1..=2)]
        args: Vec<String>,
        /// Same as `rigg default`
        #[arg(long)]
        global: bool,
    },
    /// Set the global default version
    Default {
        /// [tool] <spec>
        #[arg(num_args = 1..=2)]
        args: Vec<String>,
        /// Install the version first when it is not installed
        #[arg(long)]
        install: bool,
    },
    /// List installed versions
    #[command(alias = "ls")]
    List {
        tool: Option<Tool>,
        #[arg(long)]
        json: bool,
    },
    /// List versions available to install
    LsRemote {
        tool: Option<Tool>,
        /// LTS releases only
        #[arg(long)]
        lts: bool,
        /// Only this major version
        #[arg(long)]
        major: Option<u64>,
        /// One line per major: the newest version, its LTS codename and lifecycle state
        #[arg(long)]
        latest_per_major: bool,
        /// Include prereleases
        #[arg(long)]
        pre: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show the resolved version and where it comes from
    Current {
        tool: Option<Tool>,
        #[arg(long)]
        json: bool,
    },
    /// Print the path of the real executable that would run
    Which { tool: Option<Tool> },
    /// Print shell commands that put the resolved version first on PATH, for this terminal only
    Env {
        tool: Option<Tool>,
        #[arg(long, value_enum, default_value = "powershell")]
        shell: cmd_query::Shell,
        #[arg(long)]
        json: bool,
    },
    /// Add rigg to your PATH (--undo removes it again)
    Setup {
        /// Show what would change without changing anything
        #[arg(long)]
        dry_run: bool,
        /// Remove rigg from your PATH (its files and your installed versions stay)
        #[arg(long)]
        undo: bool,
    },
    /// Copy a Node.js that rigg did not install into rigg (the original is never changed)
    Adopt {
        /// The install folder (or the node.exe inside it)
        path: std::path::PathBuf,
        /// Show what would be copied without copying anything
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show every toolchain detected on this PC (Node, .NET, Python, Java, Go, Rust, Bun, Deno)
    Toolchains {
        #[arg(long)]
        json: bool,
    },
    /// Show global tools by ecosystem (npm -g, dotnet tools, pipx, uv tools, cargo install)
    Tools {
        #[arg(long)]
        json: bool,
    },
    /// Diagnose the rigg installation
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// npm global packages, per rigg Node version
    Global {
        #[command(subcommand)]
        cmd: GlobalCmd,
    },
    /// For the installer and the uninstaller
    #[command(hide = true)]
    Installer {
        #[command(subcommand)]
        cmd: cmd_installer::InstallerCmd,
    },
}

#[derive(Subcommand)]
enum GlobalCmd {
    /// List the global packages of a Node version
    List {
        /// Node version (default: the one `node` resolves to here)
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Install a package (`name` or `name@version`) for a Node version
    Install {
        package: String,
        #[arg(long)]
        node: Option<String>,
    },
    /// Update a package to the latest version
    Update {
        package: String,
        #[arg(long)]
        node: Option<String>,
    },
    /// Remove a package
    Uninstall {
        package: String,
        #[arg(long)]
        node: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(code) => code,
        Err(e) => {
            if let Some(u) = e.downcast_ref::<ops::Usage>() {
                eprintln!("rigg: {u}");
                return ExitCode::from(2);
            }
            eprintln!("rigg: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Install { args } => cmd_install::install(&args),
        Command::Uninstall { args, force } => cmd_install::uninstall(&args, force),
        Command::Use { args, global } => cmd_install::use_cmd(&args, global),
        Command::Default { args, install } => cmd_install::set_default(&args, install),
        Command::List { tool, json } => cmd_query::list(tool, json),
        Command::LsRemote {
            tool,
            lts,
            major,
            latest_per_major,
            pre,
            json,
        } => cmd_query::ls_remote(cmd_query::LsRemote {
            tool,
            lts,
            major,
            latest_per_major,
            pre,
            json,
        }),
        Command::Current { tool, json } => cmd_query::current(tool, json),
        Command::Which { tool } => cmd_query::which(tool),
        Command::Env { tool, shell, json } => cmd_query::env(tool, shell, json),
        Command::Setup { dry_run, undo } => cmd_setup::setup(dry_run, undo),
        Command::Adopt {
            path,
            dry_run,
            json,
        } => cmd_adopt::adopt(&path, dry_run, json),
        Command::Toolchains { json } => cmd_toolchains::toolchains(json),
        Command::Tools { json } => cmd_toolchains::tools(json),
        Command::Doctor { json } => cmd_setup::doctor(json),
        Command::Installer { cmd } => cmd_installer::run(cmd),
        Command::Global { cmd } => match cmd {
            GlobalCmd::List { node, json } => cmd_global::run(None, None, node.as_deref(), json),
            GlobalCmd::Install { package, node } => cmd_global::run(
                Some(cmd_global::Change::Install),
                Some(&package),
                node.as_deref(),
                false,
            ),
            GlobalCmd::Update { package, node } => cmd_global::run(
                Some(cmd_global::Change::Update),
                Some(&package),
                node.as_deref(),
                false,
            ),
            GlobalCmd::Uninstall { package, node } => cmd_global::run(
                Some(cmd_global::Change::Uninstall),
                Some(&package),
                node.as_deref(),
                false,
            ),
        },
    }
}
