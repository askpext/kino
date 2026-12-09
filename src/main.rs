use clap::{Parser, Subcommand};
use kino::{cache, schema::Timeline};
#[derive(Parser)]
#[command(
    name = "kino",
    version,
    about = "Headless agent-native GPU video engine"
)]
struct Args {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Validate {
        timeline: std::path::PathBuf,
    },
    Diff {
        old: std::path::PathBuf,
        new: std::path::PathBuf,
    },
}
fn run() -> anyhow::Result<bool> {
    let args = Args::parse();
    match args.command {
        Command::Validate { timeline } => {
            let t = Timeline::load(timeline)?;
            let errors = t.validate();
            println!(
                "{}",
                serde_json::json!({"valid":errors.is_empty(),"errors":errors})
            );
            Ok(errors.is_empty())
        }
        Command::Diff { old, new } => {
            let a = Timeline::load(old)?;
            let b = Timeline::load(new)?;
            a.ensure_valid()?;
            b.ensure_valid()?;
            println!("{}", serde_json::to_string(&cache::diff(&a, &b)?)?);
            Ok(true)
        }
    }
}
fn main() {
    match run() {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(e) => {
            println!(
                "{}",
                serde_json::json!({"error":{"message":format!("{e:#}")}})
            );
            std::process::exit(1);
        }
    }
}
