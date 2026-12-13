use std::io::{self, BufReader, BufWriter};

use dmrun_lsp::dap::DapServer;

fn main() {
    for arg in std::env::args().skip(1) {
        if matches!(arg.as_str(), "-h" | "--help") {
            eprintln!("Usage: dmrun-dap\nSpeaks Debug Adapter Protocol (DAP) over Content-Length framed stdio.");
            std::process::exit(0);
        }
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let writer = BufWriter::new(stdout);

    let mut server = DapServer::new(writer);
    if let Err(err) = server.run(&mut reader) {
        eprintln!("dmrun-dap error: {err:#}");
        std::process::exit(1);
    }
}
