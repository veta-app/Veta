//! Veta's command-line interface (the `veta-cli` binary). Parses arguments
//! with clap and runs headless commands through `veta-core`.

mod commands;
mod table;

use commands::{apply, convert, edit, inspect, meta};

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use veta_core::DataFrame;

/// Read and edit Parquet files from the command line. The desktop app is
/// `veta`.
#[derive(Debug, Parser)]
#[command(name = "veta-cli", version = veta_core::version::LONG)]
struct Cli {
    /// Memory Veta may use for data, e.g. 4G, 512M or 25% (default: half
    /// of RAM). On large files the process can use more: freed memory is
    /// kept a moment for reuse. To return it sooner, at no cost in speed,
    /// set the environment variable MIMALLOC_PURGE_DELAY=1.
    // Measurements in decision 136.
    #[arg(long, global = true, value_name = "SIZE", value_parser = parse_memory)]
    memory: Option<usize>,
    #[command(subcommand)]
    command: Command,
}

fn parse_memory(text: &str) -> Result<usize, String> {
    veta_core::memory::parse_budget(text).map_err(|e| e.to_string())
}

/// A headless command.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Show file layout, writer settings and metadata.
    Info { file: PathBuf },
    /// Show the schema.
    Schema { file: PathBuf },
    /// Print the first rows.
    Head {
        /// The Parquet file.
        file: PathBuf,
        /// Number of rows to print.
        #[arg(short = 'n', long, default_value_t = 10)]
        rows: usize,
    },
    /// Set one cell. Rows are numbered from 0.
    SetCell {
        /// The Parquet file.
        file: PathBuf,
        #[arg(long)]
        row: usize,
        /// The column, or a struct's field by its path (`address.city`).
        #[arg(long)]
        column: String,
        /// New value, parsed as the column's type; nested values as JSON.
        #[arg(
            long,
            required_unless_present = "null",
            conflicts_with = "null",
            allow_hyphen_values = true
        )]
        value: Option<String>,
        /// Set the cell to null instead.
        #[arg(long)]
        null: bool,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Insert empty rows at the top, at the bottom, or before row AT, from 0
    /// (the row count also appends).
    #[command(group(clap::ArgGroup::new("place").required(true).args(["top", "bottom", "at"])))]
    InsertRows {
        /// The Parquet file.
        file: PathBuf,
        #[arg(long)]
        top: bool,
        #[arg(long)]
        bottom: bool,
        #[arg(long)]
        at: Option<usize>,
        /// How many rows.
        #[arg(long, default_value_t = 1)]
        count: usize,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Remove rows: the first N, the last N, or row ranges, e.g. --rows 5
    /// --rows 10-20 or --rows 5,10-20.
    #[command(name = "remove-rows", visible_alias = "delete-rows")]
    DeleteRows {
        #[command(flatten)]
        rows: edit::RowsArgs,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Keep only some rows: the first N, the last N, or row ranges (as for
    /// remove-rows).
    KeepRows {
        #[command(flatten)]
        rows: edit::RowsArgs,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Add an empty column.
    AddColumn {
        /// The Parquet file.
        file: PathBuf,
        /// Name of the new column.
        name: String,
        /// Type, e.g. string, int64, float64, bool, date, timestamp[ms].
        #[arg(long = "type", value_name = "TYPE")]
        data_type: String,
        /// Position, from 0 (default: last).
        #[arg(long)]
        at: Option<usize>,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Remove columns.
    RemoveColumn {
        /// The Parquet file.
        file: PathBuf,
        /// The columns to remove.
        #[arg(required = true)]
        names: Vec<String>,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Rename a column.
    RenameColumn {
        /// The Parquet file.
        file: PathBuf,
        /// The column to rename.
        from: String,
        /// Its new name.
        to: String,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Move a column to a position, from 0.
    MoveColumn {
        /// The Parquet file.
        file: PathBuf,
        /// The column.
        name: String,
        /// The new position, from 0.
        #[arg(long)]
        to: usize,
        #[command(flatten)]
        output: commands::Output,
    },
    /// Read or change key/value metadata.
    Meta {
        #[command(subcommand)]
        command: meta::MetaCommand,
    },
    /// Show writer settings, or change them with the options below.
    WriterSettings(meta::WriterArgs),
    /// Column statistics, exact: count, nulls, distinct, min, max, mean,
    /// std dev, median and quartiles (and, on request, the lengths of
    /// text and lists and the most frequent value).
    Stats {
        /// The Parquet file.
        file: PathBuf,
        /// Only these columns (repeatable; default: all).
        #[arg(short, long = "column", value_name = "NAME")]
        columns: Vec<String>,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
        /// Also the most frequent value (null if none is there twice).
        #[arg(long)]
        top: bool,
        /// Also lengths: characters of text, items of lists and maps.
        #[arg(long)]
        lengths: bool,
    },
    /// Convert between Parquet, CSV and JSON (formats from the file
    /// extensions unless --format is given).
    ///
    /// The columns of a CSV are text, as in the file, unless --type or --types
    /// gives their type.
    ConvertFile(convert::ConvertArgs),
    /// Apply a recipe (steps saved from the desktop app) to a file.
    ApplyRecipe {
        /// Recipe file (.json).
        recipe: PathBuf,
        /// The Parquet file (convert CSV or JSON first).
        file: PathBuf,
        #[command(flatten)]
        output: commands::Output,
    },
}

/// Parses the process arguments. Prints help/version or an argument error
/// and exits the process when clap requires it.
pub fn parse() -> Command {
    parse_from(std::env::args_os())
}

/// Like [`parse`], for the given arguments (the first is the program name).
pub fn parse_from<I, T>(args: I) -> Command
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = Cli::parse_from(args);
    veta_core::memory::set_budget(cli.memory);
    cli.command
}

pub fn run(command: Command) -> ExitCode {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let start = std::time::Instant::now();
    // The command's name only: its arguments may hold values.
    let debug = format!("{command:?}");
    let name = debug
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned();
    log::info!("{name} started");
    let result = execute(command, &mut out);
    // With VETA_PROFILE set: where the time went.
    if let Some(timings) = veta_core::profile::timings() {
        eprintln!("VETA_PROFILE ({} threads)", veta_core::profile::threads());
        for (name, elapsed, count) in timings {
            eprintln!(
                "  {name:<40} {:>9.2} s  ({count} times)",
                elapsed.as_secs_f64()
            );
        }
        eprintln!("  {:<40} {:>9.2} s", "total", start.elapsed().as_secs_f64());
    }
    let elapsed = start.elapsed().as_secs_f64();
    match result {
        Ok(()) => {
            log::info!("{name} done in {elapsed:.2} s");
            ExitCode::SUCCESS
        }
        // Broken pipe (e.g. `veta-cli head f | head -1`) is not an error.
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            let _ = out.flush();
            // Without the values the message may quote: never data in the log.
            log::warn!("{name} failed after {elapsed:.2} s: {}", e.log_text());
            eprintln!("veta-cli: {e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug)]
pub(crate) enum Error {
    Core(veta_core::Error),
    Io(std::io::Error),
    /// A file that couldn't be read, named.
    File(std::path::PathBuf, std::io::Error),
    Usage(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Core(veta_core::Error::Io(e)) => f.write_str(&io_text(e)),
            // After "veta-cli: ", in lower case as the CLI's own (#327).
            Error::Core(e) => f.write_str(&e.message()),
            Error::Io(e) => f.write_str(&io_text(e)),
            Error::File(path, e) => write!(f, "{}: {}", path.display(), io_text(e)),
            Error::Usage(msg) => f.write_str(msg),
        }
    }
}

/// An I/O error in words of our own for the common kinds, the same on
/// every system (each words them its own way, Windows in its language,
/// #354); the system's text for the rest.
fn io_text(e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match e.kind() {
        ErrorKind::NotFound => "no such file or folder".into(),
        ErrorKind::PermissionDenied => "access denied".into(),
        ErrorKind::IsADirectory => "a folder, not a file".into(),
        ErrorKind::AlreadyExists => "already exists".into(),
        _ => format!("I/O error: {e}"),
    }
}

/// `e`, naming `path` when it is an I/O error or the file isn't of its
/// kind.
pub(crate) fn file_error(path: &std::path::Path, e: veta_core::Error) -> Error {
    use veta_core::error::ErrorCode;
    match e {
        veta_core::Error::Io(io) => Error::File(
            path.to_path_buf(),
            std::io::Error::new(io.kind(), io.to_string()),
        ),
        // Which file isn't what it should be (#305).
        veta_core::Error::Invalid(ref invalid)
            if matches!(
                invalid.code,
                ErrorCode::NotParquet
                    | ErrorCode::NotARecipe
                    | ErrorCode::NotTypes
                    | ErrorCode::Types
                    | ErrorCode::TypesColumn
            ) =>
        {
            Error::Usage(format!("{}: {}", path.display(), e.message()))
        }
        other => Error::Core(other),
    }
}

impl Error {
    /// For the log: never the values a message may quote (decision 123).
    fn log_text(&self) -> String {
        match self {
            Error::Core(e) => e.log_text(),
            Error::Io(e) => e.to_string(),
            Error::File(path, e) => format!("{}: {e}", veta_core::logging::file_kind(path)),
            Error::Usage(_) => "usage error".into(),
        }
    }
}

impl From<veta_core::Error> for Error {
    fn from(e: veta_core::Error) -> Self {
        Error::Core(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

fn execute(command: Command, out: &mut impl Write) -> Result<(), Error> {
    match command {
        Command::Info { file } => inspect::info(&file, &open(&file)?, out),
        Command::Schema { file } => inspect::schema(&open(&file)?, out),
        Command::Head { file, rows } => inspect::head(&open(&file)?, rows, out),
        Command::Stats {
            file,
            columns,
            json,
            top,
            lengths,
        } => {
            let options = inspect::StatsOptions { json, top, lengths };
            inspect::stats(&open(&file)?, columns, options, out)
        }
        command @ (Command::SetCell { .. }
        | Command::InsertRows { .. }
        | Command::DeleteRows { .. }
        | Command::KeepRows { .. }
        | Command::AddColumn { .. }
        | Command::RemoveColumn { .. }
        | Command::RenameColumn { .. }
        | Command::MoveColumn { .. }) => edit::run(command, out),
        Command::Meta { command } => meta::meta(command, out),
        Command::WriterSettings(args) => meta::writer_settings(args, out),
        Command::ConvertFile(args) => convert::convert(args, out),
        Command::ApplyRecipe {
            recipe,
            file,
            output,
        } => apply::apply(&recipe, &file, &output, out),
    }
}

/// Files are read lazily: commands read only what they print or write, so
/// memory stays bounded even for large files.
pub(crate) fn open(path: &std::path::Path) -> Result<DataFrame, Error> {
    // Reading a folder fails differently on each system.
    if path.is_dir() {
        let e = std::io::Error::from(std::io::ErrorKind::IsADirectory);
        return Err(Error::File(path.to_path_buf(), e));
    }
    // A CSV or JSON file would read as a Parquet file with a corrupt
    // footer (#320): say what to do instead.
    use commands::convert::FileFormat;
    if let Some(format @ (FileFormat::Csv | FileFormat::Json | FileFormat::Ndjson)) =
        FileFormat::from_path(path)
    {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let kind = match format {
            FileFormat::Csv => "CSV",
            _ => "JSON",
        };
        return Err(Error::Usage(format!(
            "{name} is a {kind} file and this command works on Parquet files; \
             convert it first: veta-cli convert-file {name} {stem}.parquet"
        )));
    }
    veta_core::read_parquet(path, true).map_err(|e| file_error(path, e))
}
