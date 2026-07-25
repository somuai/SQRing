mod bench;
mod mcp;
mod resp;

use std::io::{self, BufRead};

#[monoio::main]
async fn main() {
    let stdin = io::stdin();
    let handle = stdin.lock();

    for line in handle.lines() {
        match line {
            Ok(line_str) => {
                let trimmed = line_str.trim();
                if trimmed.is_empty() {
                    continue;
                }

                if let Some(resp) = mcp::handle_request(trimmed).await {
                    println!("{}", serde_json::to_string(&resp).unwrap());
                }
            }
            Err(_) => break,
        }
    }
}
