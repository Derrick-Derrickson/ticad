const USAGE: &str = "ticad <mcp|agent|view|gui|bench> [args]  (all subcommands: not yet implemented)";

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("mcp" | "agent" | "view" | "gui" | "bench") => {
            eprintln!("ticad: subcommand not yet implemented");
            std::process::exit(2);
        }
        _ => println!("{USAGE}"),
    }
}
