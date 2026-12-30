//! Console wrapper for digging into the data. Users get the map prepared by the app itself.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tracker_extract::{Game, Result, extract_all, report, save_file};

#[derive(Parser)]
struct Args {
    /// Game folder containing eldenring.exe.
    #[arg(long)]
    input: PathBuf,
    #[arg(long, default_value = "data")]
    out: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// What the app prepares, plus report.md. The folder must be new.
    All,
    /// Extract single game files; containers are unpacked into folders.
    /// `regulation.bin` or a path inside the archives, e.g. `/menu/71_maptile.tpfbhd`.
    Files { paths: Vec<String> },
}

fn main() -> Result<()> {
    let args = Args::parse();
    let game = Game::open(&args.input)?;
    let out = &args.out;
    match args.command {
        Command::All => {
            let extracted = extract_all(&game, out, &|step| println!("{step:?}"))?;
            std::fs::write(out.join("report.md"), report(&extracted)?)?;
        }
        Command::Files { paths } => {
            for path in paths {
                save_file(&game, &path, out)?;
            }
        }
    }
    Ok(())
}
