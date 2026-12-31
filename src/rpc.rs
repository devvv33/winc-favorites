//! Winc 插件协议的传输层：`Content-Length` 头分帧的 JSON-RPC 2.0。

use serde_json::Value;
use std::io::{self, BufRead, Write};

/// 读取一条消息；输入结束或帧格式错误时返回 `None`。
pub fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim();
        // 空行表示头部结束，后面是正文。
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length?];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// 写出一条消息并立即刷新。
pub fn write(mut output: impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    output.flush()
}
