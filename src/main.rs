mod bench;
mod http;
mod mcp;
mod resp;

use std::io::{self, BufRead};

enum TransportMode {
    Stdio,
    Http { listen_addr: String },
}

#[monoio::main(timer_enabled = true)]
async fn main() {
    let mode = match parse_transport_mode(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(error) => {
            eprintln!("{error}");
            return;
        }
    };

    match mode {
        TransportMode::Stdio => run_stdio().await,
        TransportMode::Http { listen_addr } => {
            if let Err(error) = http::serve(&listen_addr).await {
                eprintln!("Streamable HTTP server failed: {error}");
            }
        }
    }
}

async fn run_stdio() {
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut line = Vec::new();

    loop {
        line.clear();
        match handle.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {
                let response = match std::str::from_utf8(&line) {
                    Ok(line_str) if line_str.trim().is_empty() => None,
                    Ok(line_str) => mcp::handle_request(line_str.trim()).await,
                    Err(_) => Some(mcp::json_rpc_input_error(mcp::MALFORMED_JSON)),
                };
                if let Some(response) = response {
                    println!("{}", serde_json::to_string(&response).unwrap());
                }
            }
            Err(_) => break,
        }
    }
}

fn parse_transport_mode(args: impl IntoIterator<Item = String>) -> Result<TransportMode, String> {
    let mut transport = "stdio".to_string();
    let mut listen_addr = "127.0.0.1:3000".to_string();
    let mut args = args.into_iter();

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--transport" => {
                transport = args
                    .next()
                    .ok_or_else(|| "--transport requires stdio or http".to_string())?;
            }
            "--listen" => {
                listen_addr = args
                    .next()
                    .ok_or_else(|| "--listen requires HOST:PORT".to_string())?;
            }
            "--help" | "-h" => {
                return Err(
                    "usage: iouring-mcp-redis [--transport stdio|http] [--listen HOST:PORT]"
                        .to_string(),
                );
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }

    match transport.as_str() {
        "stdio" => Ok(TransportMode::Stdio),
        "http" => Ok(TransportMode::Http { listen_addr }),
        _ => Err(format!("unsupported transport: {transport}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_transport_mode, TransportMode};

    #[test]
    fn stdio_remains_the_default_transport() {
        assert!(matches!(
            parse_transport_mode(Vec::<String>::new()),
            Ok(TransportMode::Stdio)
        ));
    }

    #[test]
    fn http_transport_requires_explicit_selection() {
        let mode = parse_transport_mode(vec![
            "--transport".to_string(),
            "http".to_string(),
            "--listen".to_string(),
            "127.0.0.1:3210".to_string(),
        ])
        .unwrap();
        assert!(matches!(
            mode,
            TransportMode::Http { listen_addr } if listen_addr == "127.0.0.1:3210"
        ));
    }
}
