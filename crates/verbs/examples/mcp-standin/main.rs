//! A stand-in for the remote MCP servers of Linear, Stripe, GitHub,
//! Atlassian and Zapier (HubSpot), for benchmarks that must not touch a
//! real account:
//!
//! ```text
//! cargo run -p trice-verbs --example mcp-standin -- \
//!     --service linear --port 8931 --record calls.json --state state.json
//! trice add http://127.0.0.1:8931/mcp linear
//! ```
//!
//! It serves MCP over HTTP on 127.0.0.1 (or over stdin and stdout with
//! `--stdio`), keeps simple state seeded from `--state` if that file
//! exists and written back after every call, and records every call
//! (tool, arguments, result) as a JSON array in `--record`.

mod standin;

use std::net::TcpListener;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match standin::parse(&args) {
        Ok(cli) => cli,
        Err(why) => {
            eprintln!("mcp-standin: {why}");
            return ExitCode::FAILURE;
        }
    };
    let server = match standin::Standin::new(&cli.service, cli.record, cli.state, cli.token) {
        Ok(server) => server,
        Err(why) => {
            eprintln!("mcp-standin: {why}");
            return ExitCode::FAILURE;
        }
    };
    if cli.stdio {
        server.serve_stdio();
        return ExitCode::SUCCESS;
    }
    let listener = match TcpListener::bind(("127.0.0.1", cli.port)) {
        Ok(listener) => listener,
        Err(why) => {
            eprintln!("mcp-standin: cannot listen on port {}: {why}", cli.port);
            return ExitCode::FAILURE;
        }
    };
    if let Ok(address) = listener.local_addr() {
        println!(
            "mcp-standin {} listening on http://{address}/mcp",
            cli.service
        );
    }
    server.serve_http(&listener);
    ExitCode::SUCCESS
}
