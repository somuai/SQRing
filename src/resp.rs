use anyhow::{anyhow, Result};
use monoio::io::{AsyncReadRentExt, AsyncWriteRentExt};
use monoio::net::TcpStream;

pub struct RespClient {
    stream: TcpStream,
}

impl RespClient {
    pub async fn connect(addr: &str) -> Result<Self> {
        let stream = TcpStream::connect(addr).await?;
        Ok(Self { stream })
    }

    pub async fn send_command(&mut self, args: &[&str]) -> Result<String> {
        let mut cmd = format!("*{}\r\n", args.len());
        for arg in args {
            cmd.push_str(&format!("${}\r\n{}\r\n", arg.len(), arg));
        }

        let buf = cmd.into_bytes();
        let (res, _buf) = self.stream.write_all(buf).await;
        res?;

        let mut read_buf = vec![0u8; 4096];
        let (res, read_buf) = self.stream.read(read_buf).await;
        let n = res?;

        if n == 0 {
            return Err(anyhow!("Redis connection closed"));
        }

        let response = String::from_utf8_lossy(&read_buf[..n]);
        parse_resp(&response)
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
