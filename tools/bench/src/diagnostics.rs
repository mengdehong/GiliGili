use crate::report;
#[cfg(target_os = "macos")]
use crate::platform;
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Desktop app end-to-end performance benchmarks")]
pub struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Check macOS instrumentation and installed targets")]
    Doctor,
    #[command(about = "List active macOS displays and their zero-based indices")]
    Displays,
    #[command(about = "Compare two saved results for the same scenario")]
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
        #[arg(long, value_enum, default_value = "table")]
        format: report::Format,
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    #[command(about = "Render one saved result or a multi-scenario suite")]
    Report {
        #[arg(
            value_name = "RESULT",
            required_unless_present = "suite",
            conflicts_with = "suite"
        )]
        result: Option<PathBuf>,
        #[arg(long, value_name = "RESULT", num_args = 2..)]
        suite: Vec<PathBuf>,
        #[arg(long, requires = "suite", conflicts_with = "result", value_parser = nonempty_title)]
        title: Option<String>,
        #[arg(long, value_enum)]
        format: Option<report::Format>,
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
}

fn nonempty_title(title: &str) -> Result<String, &'static str> {
    let title = title.trim();
    if title.is_empty() {
        Err("title cannot be empty")
    } else {
        Ok(title.into())
    }
}

pub fn execute(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Doctor => doctor(),
        Commands::Displays => displays(),
        Commands::Compare { baseline, candidate, format, out } => {
            let text = report::render_comparison(
                report::Input {
                    result: &report::read(&baseline)?,
                    path: &baseline,
                    output: out.as_deref(),
                },
                report::Input {
                    result: &report::read(&candidate)?,
                    path: &candidate,
                    output: out.as_deref(),
                },
                format,
            )?;
            report::write(&text, out.as_deref(), &[&baseline, &candidate])
        }
        Commands::Report { result, suite, title, format, out } => {
            if let Some(path) = result {
                let text = report::render(
                    report::Input {
                        result: &report::read(&path)?,
                        path: &path,
                        output: out.as_deref(),
                    },
                    format.unwrap_or(report::Format::Table),
                );
                return report::write(&text, out.as_deref(), &[&path]);
            }
            let format = format.unwrap_or(report::Format::Markdown);
            anyhow::ensure!(format != report::Format::Table, "--suite supports markdown or html");
            let results = suite
                .iter()
                .map(|path| report::read(path))
                .collect::<Result<Vec<_>>>()?;
            let inputs = suite
                .iter()
                .zip(&results)
                .map(|(path, result)| report::Input { result, path, output: out.as_deref() })
                .collect::<Vec<_>>();
            let text = report::render_suite(&inputs, title.as_deref(), format)?;
            let sources = suite.iter().map(PathBuf::as_path).collect::<Vec<_>>();
            report::write(&text, out.as_deref(), &sources)
        }
    }
}

#[cfg(target_os = "macos")]
fn doctor() -> Result<()> {
    platform::macos::doctor(&platform::macos::Macos);
    Ok(())
}

#[cfg(target_os = "macos")]
fn displays() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&platform::macos::active_displays()?)?);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn displays() -> Result<()> {
    anyhow::bail!("bench displays requires macOS")
}

#[cfg(not(target_os = "macos"))]
fn doctor() -> Result<()> {
    anyhow::bail!("bench doctor requires macOS; report is available on this platform")
}
