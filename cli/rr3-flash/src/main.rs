// SPDX-License-Identifier: Apache-2.0
//! `rr3-flash`：跨芯片平台统一烧录入口（S42-1/2）。
//!
//! 命令面固定为 doctor/targets/verify/plan/flash/verify-boot/backup/recover/
//! provision/install-distro；退出码见契约 `exit_codes`；所有错误带 code/message/hint，
//! `--json` 输出结构化结果，默认中文文本。

mod adapter;
mod args;
mod backup;
mod bkmeta;
mod blk;
mod block;
mod boot;
mod cmds;
mod env;
mod err;
mod esp;
mod fat_prov;
mod hold;
mod host_snap;
mod inst;
mod manifest;
mod ota;
mod part;
mod prov;
mod prov_bundle;
mod prov_dev;
mod prov_img;
mod rk;
mod rk_bk;
mod stream;
mod tar_util;
mod targets;
mod verify;

#[cfg(test)]
mod tests;

use args::{rr3_parse, Rr3Args};
use err::{rr3_err, Rr3Err, RR3_OK, RR3_USAGE};

type Rr3CmdFn = fn(&Rr3Args) -> Result<String, Rr3Err>;

fn rr3_usage() -> &'static str {
    "rr3-flash — 洛克三号跨芯片平台统一烧录入口（S42）\n\
用法:\n\
  rr3-flash doctor [--json]\n\
  rr3-flash targets [--json]\n\
  rr3-flash verify --artifact <image-manifest.toml> [--pubkey <hex|文件>] [--insecure-skip-verify] [--json]\n\
  rr3-flash plan --target <id> --artifact <image-manifest.toml> [--mode <full|preserve-nvs|app-only|erase>] [--json]\n\
  rr3-flash flash --target <id> --artifact <image-manifest.toml> [--mode <...>] [--check-only] [--json]\n\
  rr3-flash block --device <path> [--image <path>] [--write --yes] [--allow-fixed] [--json]\n\
  rr3-flash verify-boot --target <id> --artifact <manifest> [--port <dev>|--host <h>] [--baud <n>] [--timeout <s>] [--report <file>] [--json]\n\
  rr3-flash backup|recover|provision ...（按 targets 矩阵分派；provision 支持 --out/--device/--root）\n\
  rr3-flash provision-image --target <pi4b|rk3566|k1|k3|host-distro> --image <镜像|bundle> --from <rr3-provision.toml> [--json]\n\
  rr3-flash install-distro --target host-distro --bundle <bundle.tar.gz> [--check-only] [--root <dir>] [--yes] [--json]\n\
退出码: 0 ok / 2 usage / 3 manifest / 4 integrity / 5 target / 6 flash / 7 verify-boot / 8 permission / 9 unsupported"
}

fn rr3_cmd_vboot(a: &Rr3Args) -> Result<String, Rr3Err> {
    cmds::rr3_cmd_vboot(a)
}
fn rr3_cmd_backup(a: &Rr3Args) -> Result<String, Rr3Err> {
    cmds::rr3_cmd_backup(a)
}
fn rr3_cmd_recover(a: &Rr3Args) -> Result<String, Rr3Err> {
    cmds::rr3_cmd_recover(a)
}
fn rr3_cmd_prov(a: &Rr3Args) -> Result<String, Rr3Err> {
    prov::rr3_cmd_provision(a)
}
fn rr3_cmd_prov_img(a: &Rr3Args) -> Result<String, Rr3Err> {
    prov_img::rr3_cmd_prov_img(a)
}
fn rr3_cmd_inst(a: &Rr3Args) -> Result<String, Rr3Err> {
    inst::rr3_cmd_install(a)
}
fn rr3_cmd_ota(a: &Rr3Args) -> Result<String, Rr3Err> {
    ota::rr3_cmd_ota(a)
}

const RR3_CMDS: [(&str, Rr3CmdFn); 13] = [
    ("doctor", cmds::rr3_cmd_doctor),
    ("targets", cmds::rr3_cmd_targets),
    ("verify", cmds::rr3_cmd_verify),
    ("plan", cmds::rr3_cmd_plan),
    ("flash", cmds::rr3_cmd_flash),
    ("block", cmds::rr3_cmd_block),
    ("verify-boot", rr3_cmd_vboot),
    ("backup", rr3_cmd_backup),
    ("recover", rr3_cmd_recover),
    ("provision", rr3_cmd_prov),
    ("provision-image", rr3_cmd_prov_img),
    ("install-distro", rr3_cmd_inst),
    ("ota-push", rr3_cmd_ota),
];

fn rr3_dispatch(a: &Rr3Args) -> Result<String, Rr3Err> {
    if !a.rest.is_empty() {
        return Err(rr3_err(
            RR3_USAGE,
            format!("多余的位置参数：{}", a.rest.join(" ")),
            "参数须带 -- 开关；运行 `rr3-flash --help` 查看用法",
        ));
    }
    let cmd = a.cmd.as_deref().unwrap_or("");
    adapter::rr3_matrix_guard(a, cmd)?;
    for (name, f) in RR3_CMDS {
        if cmd == name {
            return f(a);
        }
    }
    Err(rr3_err(
        RR3_USAGE,
        format!("未知命令 {cmd}"),
        "运行 `rr3-flash --help` 查看命令列表",
    ))
}

fn rr3_exit(a: &Rr3Args) -> ! {
    match rr3_dispatch(a) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            std::process::exit(RR3_OK);
        }
        Err(e) => {
            e.rr3_show(a.has("--json"));
            std::process::exit(e.code);
        }
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let a = match rr3_parse(&argv) {
        Ok(a) => a,
        Err(e) => {
            e.rr3_show(argv.iter().any(|x| x == "--json"));
            std::process::exit(e.code);
        }
    };
    if a.has("--help") {
        println!("{}", rr3_usage());
        std::process::exit(RR3_OK);
    }
    if a.cmd.is_none() {
        eprintln!("{}", rr3_usage());
        std::process::exit(RR3_USAGE);
    }
    rr3_exit(&a);
}
