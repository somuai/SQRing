use anyhow::{anyhow, Result};
use monoio::buf::FixedBufferRegistry;
use monoio::io::{AsyncReadRent, AsyncWriteRentExt};
use monoio::net::TcpStream;

const RESP_FIXED_BUFFER_SIZE: usize = 16 * 1024;
const RESP_SHARED_BUFFER_COUNT: u16 = 64;

pub struct RespClient {
    stream: TcpStream,
    fixed_buffers: FixedBufferRegistry,
}

impl RespClient {
    pub async fn connect(addr: &str) -> Result<Self> {
        let stream = TcpStream::connect(addr).await?;
        let fixed_buffers =
            FixedBufferRegistry::shared(RESP_SHARED_BUFFER_COUNT, RESP_FIXED_BUFFER_SIZE)?;
        Ok(Self {
            stream,
            fixed_buffers,
        })
    }

    pub async fn send_command(&mut self, args: &[&str]) -> Result<String> {
        let mut cmd = format!("*{}\r\n", args.len());
        for arg in args {
            cmd.push_str(&format!("${}\r\n{}\r\n", arg.len(), arg));
        }

        let command = cmd.into_bytes();
        if command.len() <= RESP_FIXED_BUFFER_SIZE {
            let mut write_buf = self
                .fixed_buffers
                .acquire_any()
                .ok_or_else(|| anyhow!("registered RESP buffer pool is exhausted"))?;
            write_buf.copy_from_slice(&command)?;
            let (result, _) = self.stream.write_all(write_buf).await;
            result?;
        } else {
            let (result, _) = self.stream.write_all(command).await;
            result?;
        }

        let mut read_buf = self
            .fixed_buffers
            .acquire_any()
            .ok_or_else(|| anyhow!("registered RESP buffer pool is exhausted"))?;
        read_buf.clear();
        let (result, read_buf) = self.stream.read(read_buf).await;
        let n = result?;

        if n == 0 {
            return Err(anyhow!("Redis connection closed"));
        }

        let response = String::from_utf8_lossy(&read_buf[..n]);
        parse_resp(&response)
    }

    #[cfg(test)]
    fn uses_kernel_registered_buffers(&self) -> bool {
        self.fixed_buffers.is_kernel_registered()
    }

    pub async fn set(&mut self, key: &str, value: &str) -> Result<String> {
        self.send_command(&["SET", key, value]).await
    }

    pub async fn get(&mut self, key: &str) -> Result<String> {
        self.send_command(&["GET", key]).await
    }

    pub async fn del(&mut self, key: &str) -> Result<String> {
        self.send_command(&["DEL", key]).await
    }

    pub async fn hset(&mut self, key: &str, field: &str, value: &str) -> Result<String> {
        self.send_command(&["HSET", key, field, value]).await
    }

    pub async fn hget(&mut self, key: &str, field: &str) -> Result<String> {
        self.send_command(&["HGET", key, field]).await
    }
}

fn parse_resp(input: &str) -> Result<String> {
    if input.is_empty() {
        return Ok("(nil)".to_string());
    }

    let first_char = input.chars().next().unwrap();
    let payload = &input[1..];

    match first_char {
        '+' => Ok(payload.trim_end_matches("\r\n").to_string()),
        '-' => Err(anyhow!("Redis Error: {}", payload.trim_end_matches("\r\n"))),
        ':' => Ok(payload.trim_end_matches("\r\n").to_string()),
        '$' => {
            if payload.starts_with("-1") {
                Ok("(nil)".to_string())
            } else if let Some(idx) = payload.find("\r\n") {
                let rest = &payload[idx + 2..];
                Ok(rest.trim_end_matches("\r\n").to_string())
            } else {
                Ok(payload.trim_end_matches("\r\n").to_string())
            }
        }
        '*' => Ok(input.trim_end_matches("\r\n").to_string()),
        _ => Ok(input.trim_end_matches("\r\n").to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    #[monoio::test_all]
    async fn resp_client_uses_fixed_ops_only_on_the_io_uring_path() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 128];
            let read = stream.read(&mut request).unwrap();
            assert!(std::str::from_utf8(&request[..read])
                .unwrap()
                .contains("SET"));
            stream.write_all(b"+OK\r\n").unwrap();
        });

        let before = monoio::buf::fixed_io_stats();
        let mut client = RespClient::connect(&address.to_string()).await.unwrap();
        let native = client.uses_kernel_registered_buffers();
        assert_eq!(client.set("agent", "value").await.unwrap(), "OK");
        let after = monoio::buf::fixed_io_stats();
        if native {
            assert!(after.fixed_writes > before.fixed_writes);
            assert!(after.fixed_reads > before.fixed_reads);
        } else {
            assert_eq!(after.fixed_writes, before.fixed_writes);
            assert_eq!(after.fixed_reads, before.fixed_reads);
        }
        drop(client);
        server.join().unwrap();
    }
}
