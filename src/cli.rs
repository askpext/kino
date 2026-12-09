use crate::{analyze, cache, engine::Engine, schema::Timeline};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
#[derive(Parser)]
#[command(
    name = "kino",
    version,
    about = "Headless agent-native GPU video engine"
)]
pub struct Args {
    #[arg(long, global = true)]
    pub json: bool,
    #[arg(long, global = true)]
    pub font: Option<PathBuf>,
    #[arg(long, global = true)]
    pub gpu: Option<String>,
    #[arg(long, global = true, default_value = "auto")]
    pub encoder: String,
    #[command(subcommand)]
    pub command: Command,
}
#[derive(Subcommand)]
pub enum Command {
    Bench {
        #[arg(long)]
        quick: bool,
        #[arg(long, default_value = "BENCHMARKS.md")]
        out_md: PathBuf,
        #[arg(long, default_value = "bench.json")]
        out_json: PathBuf,
    },
    Devices,
    Serve,
    Render {
        timeline: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        cache_dir: Option<PathBuf>,
    },
    Validate {
        timeline: PathBuf,
    },
    Diff {
        old: PathBuf,
        new: PathBuf,
    },
    Frame {
        timeline: PathBuf,
        #[arg(long)]
        at: u64,
        #[arg(long, default_value_t = 1.0)]
        scale: f64,
        #[arg(long)]
        hud: bool,
        #[arg(short, long)]
        output: PathBuf,
    },
    ContactSheet {
        timeline: PathBuf,
        #[arg(long, default_value_t = 0)]
        from: u64,
        #[arg(long)]
        to: Option<u64>,
        #[arg(long, default_value_t = 8)]
        count: u32,
        #[arg(long, default_value_t = 4)]
        cols: u32,
        #[arg(long, default_value_t = 0.25)]
        scale: f64,
        #[arg(long)]
        hud: bool,
        #[arg(short, long)]
        output: PathBuf,
    },
    Analyze {
        media: PathBuf,
        #[arg(long,default_value_t=-32.0,allow_hyphen_values=true)]
        noise_db: f64,
        #[arg(long, default_value_t = 350)]
        min_silence_ms: u64,
    },
}
pub fn run() -> anyhow::Result<bool> {
    let args = Args::parse();
    match args.command {
        Command::Bench {
            quick,
            out_md,
            out_json,
        } => {
            crate::bench::run(
                quick,
                &out_md,
                &out_json,
                args.gpu.as_deref(),
                &args.encoder,
            )?;
            Ok(true)
        }
        Command::Devices => {
            println!("{}", crate::gpu::devices());
            Ok(true)
        }
        Command::Serve => {
            if let Err(e) = crate::rpc::serve_with_options(
                args.font.as_deref(),
                args.gpu.as_deref(),
                Some(&args.encoder),
            ) {
                eprintln!(
                    "{}",
                    serde_json::json!({"error":{"message":format!("{e:#}")}})
                );
                return Ok(false);
            }
            Ok(true)
        }
        Command::Render {
            timeline,
            output,
            cache_dir,
        } => {
            let t = Timeline::load(timeline)?;
            t.ensure_valid()?;
            let mut engine = Engine::with_options(
                args.font.as_deref(),
                args.gpu.as_deref(),
                Some(&args.encoder),
            )?;
            let report = crate::render::render(
                &mut engine,
                &t,
                &output,
                &cache_dir.unwrap_or_else(cache::default_dir),
                |event| eprintln!("{event}"),
            )?;
            println!("{}", serde_json::to_string(&report)?);
            Ok(true)
        }
        Command::Validate { timeline } => {
            let report = crate::schema::validate_file(timeline)?;
            println!("{report}");
            Ok(report["valid"] == true)
        }
        Command::Diff { old, new } => {
            let a = Timeline::load(old)?;
            let b = Timeline::load(new)?;
            a.ensure_valid()?;
            b.ensure_valid()?;
            println!("{}", serde_json::to_string(&cache::diff(&a, &b)?)?);
            Ok(true)
        }
        Command::Frame {
            timeline,
            at,
            scale,
            hud,
            output,
        } => {
            let t = Timeline::load(timeline)?;
            t.ensure_valid()?;
            let mut engine = Engine::with_options(
                args.font.as_deref(),
                args.gpu.as_deref(),
                Some(&args.encoder),
            )?;
            let now = std::time::Instant::now();
            let img = engine.frame(&t, at, scale, hud)?;
            img.save(&output)?;
            println!(
                "{}",
                serde_json::json!({"outputPath":output,"width":img.width(),"height":img.height(),"renderMs":now.elapsed().as_secs_f64()*1000.0})
            );
            Ok(true)
        }
        Command::ContactSheet {
            timeline,
            from,
            to,
            count,
            cols,
            scale,
            hud,
            output,
        } => {
            let t = Timeline::load(timeline)?;
            t.ensure_valid()?;
            let mut engine = Engine::with_options(
                args.font.as_deref(),
                args.gpu.as_deref(),
                Some(&args.encoder),
            )?;
            let now = std::time::Instant::now();
            let img = engine.contact_sheet(
                &t,
                from,
                to.unwrap_or(t.duration_ms()),
                count,
                cols,
                scale,
                hud,
            )?;
            img.save(&output)?;
            println!(
                "{}",
                serde_json::json!({"outputPath":output,"width":img.width(),"height":img.height(),"renderMs":now.elapsed().as_secs_f64()*1000.0})
            );
            Ok(true)
        }
        Command::Analyze {
            media,
            noise_db,
            min_silence_ms,
        } => {
            println!("{}", analyze::analyze(&media, noise_db, min_silence_ms)?);
            Ok(true)
        }
    }
}
