#![forbid(unsafe_code)]

use nex_lsp::LspServer;
use std::io;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut server = LspServer::new();
    if let Err(e) = server.serve_io(&mut reader, &mut writer) {
        eprintln!("nexary-lsp error: {e}");
        std::process::exit(1);
    }
}
