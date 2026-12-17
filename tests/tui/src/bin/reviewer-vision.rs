use anyhow::Result;
use clap::Parser;
use reviewer_tui_tests::vision::{Setup, serve};

#[derive(Parser)]
#[command(
    about = "Run the vision MCP server over standard input and output",
    after_help = "The repository registers this server through scripts/vision-mcp in .mcp.json.
The start tool runs this checkout in a private herdr-app on a headless display.
Use screenshot to see it. See .agents/skills/visual-testing for details."
)]
struct Options;

fn main() -> Result<()> {
    Options::parse();
    serve(Setup::from_env())
}
