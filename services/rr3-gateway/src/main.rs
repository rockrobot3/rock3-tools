// SPDX-License-Identifier: Apache-2.0
//! rr3-gateway —— classic 端侧终端的局域网 WebSocket 本地语音网关。
//! 监听 LAN ws://，收 PCM/DoA → 硅基流动 ASR → 唤醒词 → DeepSeek LLM →
//! 硅基流动 TTS → 流式 PCM/动作回传；密钥只从环境变量读取，不入日志。

mod cloud;
mod config;
mod session;
mod ws;

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::cloud::Rr3Cloud;
use crate::config::{rr3_cfg_load, Rr3GwCfg};
use crate::session::Rr3Session;
use crate::ws::Rr3WsConn;

const RR3_MAX_CONNS: usize = 8;

const RR3_USAGE: &str = "用法: rr3-gateway [--listen <ip:port>] [--help]\n\
     环境变量: RR3_GATEWAY_ADDR / RR3_GATEWAY_TOKEN / RR3_GATEWAY_ASR_KEY /\n\
     RR3_GATEWAY_LLM_KEY / RR3_GATEWAY_TTS_KEY（或 RR3_CLOUD_API_KEY）";

/// 显式求助（`--help`/`-h`）走 stdout 退 0；误用走 stderr 退 2（全仓同口径）。
fn rr3_cli() -> Result<Option<String>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = rr3_cli_of(&args)?;
    if out.is_none() {
        println!("{RR3_USAGE}");
    }
    Ok(out)
}

fn rr3_cli_of(args: &[String]) -> Result<Option<String>, String> {
    let mut listen = String::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if (arg == "--help") | (arg == "-h") {
            return Ok(None);
        } else if arg == "--listen" {
            let Some(v) = args.get(i + 1) else {
                return Err("--listen 缺少地址参数".to_string());
            };
            let v = v.trim();
            if v.is_empty() {
                return Err("--listen 地址为空".to_string());
            }
            if v.starts_with('-') {
                return Err(format!("--listen 缺地址：收到疑似开关的 {v}"));
            }
            listen = v.to_string();
            i += 2;
        } else {
            return Err(format!("未知参数 {arg}"));
        }
    }
    Ok(Some(listen))
}

fn rr3_peer(stream: &TcpStream) -> String {
    stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

fn rr3_conn(stream: TcpStream, cfg: Arc<Rr3GwCfg>, id: u64) {
    let peer = rr3_peer(&stream);
    eprintln!("[gw#{id}] 接入 peer={peer}");
    let mut conn = match Rr3WsConn::rr3_accept(stream) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[gw#{id}] 握手失败 peer={peer}: {e}");
            return;
        }
    };
    let mut voice = Rr3Cloud::rr3_new(cfg.clone());
    let mut sess = Rr3Session::rr3_new(cfg, id);
    match sess.rr3_run(&mut conn, &mut voice) {
        Ok(()) => eprintln!("[gw#{id}] 断开 peer={peer}"),
        Err(e) => eprintln!("[gw#{id}] 异常断开 peer={peer}: {e}"),
    }
}

fn rr3_accept(listener: &TcpListener) -> TcpStream {
    loop {
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(e) => {
                eprintln!("[gw] accept 失败: {e}");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

fn rr3_dispatch(stream: TcpStream, cfg: Arc<Rr3GwCfg>, id: u64, live: Arc<AtomicUsize>) {
    if live.load(Ordering::Relaxed) >= RR3_MAX_CONNS {
        eprintln!(
            "[gw] 并发连接已满（>{RR3_MAX_CONNS}），拒收 peer={}",
            rr3_peer(&stream)
        );
        return;
    }
    live.fetch_add(1, Ordering::Relaxed);
    let live2 = live.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("gw-{id}"))
        .spawn(move || {
            rr3_conn(stream, cfg, id);
            live2.fetch_sub(1, Ordering::Relaxed);
        });
    if let Err(e) = spawned {
        live.fetch_sub(1, Ordering::Relaxed);
        eprintln!("[gw] 连接线程起栈失败 id={id}: {e}");
    }
}

fn rr3_serve(cfg: Arc<Rr3GwCfg>) -> Result<(), String> {
    let listener =
        TcpListener::bind(&cfg.listen).map_err(|e| format!("监听 {} 失败: {e}", cfg.listen))?;
    eprintln!(
        "[gw] 启动 listen={} token={} wake={:?} asr={} llm={} tts={}",
        cfg.listen,
        ["off", "on"][usize::from(cfg.token.is_some())],
        cfg.wake.phrases,
        cfg.asr.base,
        cfg.llm.base,
        cfg.tts.base
    );
    let live = Arc::new(AtomicUsize::new(0));
    let mut next_id: u64 = 1;
    loop {
        let stream = rr3_accept(&listener);
        rr3_dispatch(stream, cfg.clone(), next_id, live.clone());
        next_id = next_id.wrapping_add(1);
    }
}

fn rr3_main() -> Result<(), i32> {
    let Some(listen) = rr3_cli().map_err(|e| {
        eprintln!("[gw] 参数错误: {e}\n{RR3_USAGE}");
        2
    })?
    else {
        return Ok(());
    };
    let mut cfg = rr3_cfg_load().map_err(|e| {
        eprintln!("[gw] 配置错误: {e}");
        2
    })?;
    if !listen.is_empty() {
        cfg.listen = listen;
    }
    rr3_serve(Arc::new(cfg)).map_err(|e| {
        eprintln!("[gw] 启动失败: {e}");
        1
    })
}

fn main() {
    if let Err(code) = rr3_main() {
        std::process::exit(code);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cli_tests {
    use super::rr3_cli_of;

    fn args(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cli_listen_and_help() {
        assert_eq!(rr3_cli_of(&args(&[])).unwrap(), Some(String::new()));
        assert_eq!(
            rr3_cli_of(&args(&["--listen", " 127.0.0.1:9 "]))
                .unwrap()
                .as_deref(),
            Some("127.0.0.1:9")
        );
        assert_eq!(rr3_cli_of(&args(&["--help"])).unwrap(), None);
        assert_eq!(rr3_cli_of(&args(&["-h"])).unwrap(), None);
        assert!(rr3_cli_of(&args(&["--listen"])).is_err());
        assert!(rr3_cli_of(&args(&["--listen", "--help"])).is_err());
        assert!(rr3_cli_of(&args(&["--bogus"])).is_err());
    }
}
