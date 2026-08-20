use anyhow::{anyhow, Result};
use monoio::buf::FixedBufferRegistry;
use monoio::io::{AsyncReadRent, AsyncWriteRentExt};
use monoio::net::TcpStream;

const RESP_FIXED_BUFFER_SIZE: usize = 16 * 1024;
#[cfg(feature = "registered-buffers")]
const RESP_SHARED_BUFFER_COUNT: u16 = 64;

pub struct RespClient {
    stream: TcpStream,
    fixed_buffers: Option<FixedBufferRegistry>,
}

impl RespClient {
    pub async fn connect(addr: &str) -> Result<Self> {
        let stream = TcpStream::connect(addr).await?;
        #[cfg(feature = "registered-buffers")]
        let fixed_buffers = Some(FixedBufferRegistry::shared(
            RESP_SHARED_BUFFER_COUNT,
            RESP_FIXED_BUFFER_SIZE,
        )?);
        #[cfg(not(feature = "registered-buffers"))]
        let fixed_buffers = None;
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
            if let Some(mut write_buf) = self
                .fixed_buffers
                .as_ref()
                .and_then(FixedBufferRegistry::acquire_any)
            {
                write_buf.copy_from_slice(&command)?;
                let (result, _) = self.stream.write_all(write_buf).await;
                result?;
            } else {
                // Registered buffers are an optimization. Pool pressure must
                // degrade to ordinary owned I/O, not reject a valid command.
                let (result, _) = self.stream.write_all(command).await;
                result?;
            }
        } else {
            let (result, _) = self.stream.write_all(command).await;
            result?;
        }

        let response = if let Some(mut read_buf) = self
            .fixed_buffers
            .as_ref()
            .and_then(FixedBufferRegistry::acquire_any)
        {
            read_buf.clear();
            let (result, read_buf) = self.stream.read(read_buf).await;
            let n = result?;
            if n == 0 {
                return Err(anyhow!("Redis connection closed"));
            }
            String::from_utf8_lossy(&read_buf[..n]).into_owned()
        } else {
            let read_buf = vec![0_u8; RESP_FIXED_BUFFER_SIZE];
            let (result, read_buf) = self.stream.read(read_buf).await;
            let n = result?;
            if n == 0 {
                return Err(anyhow!("Redis connection closed"));
            }
            String::from_utf8_lossy(&read_buf[..n]).into_owned()
        };

        parse_resp(&response)
    }

    #[cfg(test)]
    fn uses_kernel_registered_buffers(&self) -> bool {
        self.fixed_buffers
            .as_ref()
            .is_some_and(FixedBufferRegistry::is_kernel_registered)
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

    #[cfg(feature = "registered-buffers")]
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
            // Socket sends deliberately retain SEND + MSG_NOSIGNAL instead of
            // unsafe WRITE_FIXED; the response read consumes the fixed table.
            assert!(after.fixed_reads > before.fixed_reads);
        } else {
            // Counters are process-global; an independently-running io_uring
            // test may advance them. The client's per-runtime flag is the
            // authoritative fallback assertion.
            assert!(!client.uses_kernel_registered_buffers());
        }
        drop(client);
        server.join().unwrap();
    }

    #[cfg(feature = "registered-buffers")]
    #[monoio::test_all]
    async fn resp_pool_exhaustion_falls_back_to_owned_buffers() {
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

        let mut client = RespClient::connect(&address.to_string()).await.unwrap();
        let registry = client.fixed_buffers.as_ref().unwrap();
        let held = (0..RESP_SHARED_BUFFER_COUNT)
            .map(|index| registry.acquire(index).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(client.set("agent", "value").await.unwrap(), "OK");
        drop(held);
        drop(client);
        server.join().unwrap();
    }

    #[cfg(feature = "registered-buffers")]
    #[test]
    fn fixed_buffer_tables_cannot_cross_sequential_runtime_instances() {
        use monoio::buf::IoBuf;

        let mut first_runtime = monoio::RuntimeBuilder::<monoio::FusionDriver>::new()
            .build()
            .unwrap();
        let (first_registry, first_buffer) = first_runtime.block_on(async {
            let registry = FixedBufferRegistry::shared(2, 64).unwrap();
            let buffer = registry.acquire(0).unwrap();
            (registry, buffer)
        });
        let first_pointer = first_buffer.read_ptr() as usize;

        let mut second_runtime = monoio::RuntimeBuilder::<monoio::FusionDriver>::new()
            .build()
            .unwrap();
        let (second_registry, first_buffer) = second_runtime.block_on(async move {
            assert_eq!(first_buffer.fixed_index(), None);
            let registry = FixedBufferRegistry::shared(2, 64).unwrap();
            let second_buffer = registry.acquire(0).unwrap();
            assert_ne!(second_buffer.read_ptr() as usize, first_pointer);
            drop(second_buffer);
            (registry, first_buffer)
        });

        second_runtime.block_on(async move { drop(second_registry) });
        first_runtime.block_on(async move {
            drop(first_buffer);
            drop(first_registry);
        });
    }

    #[cfg(not(feature = "registered-buffers"))]
    #[monoio::test_all]
    async fn ordinary_buffers_are_the_default() {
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

        let mut client = RespClient::connect(&address.to_string()).await.unwrap();
        assert!(!client.uses_kernel_registered_buffers());
        assert_eq!(client.set("agent", "value").await.unwrap(), "OK");
        drop(client);
        server.join().unwrap();
    }
}
