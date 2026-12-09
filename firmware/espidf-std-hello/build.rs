// SPDX-License-Identifier: Apache-2.0
//! 链接参数接力（机制归 `rock3-base/build-support` 单点；0.0.5 增补轮四 批W1）。
//!
//! esp-idf-sys 的 build 脚本经 `cargo:rustc-link-arg` 发射的 `--ldproxy-linker`
//! 与 sysroot 参数只作用于它自己包内的 bins/examples（它没有 bin，全被丢弃）；
//! 依赖方 bins 必须经 `links = "esp_idf"` 元数据取回转发，否则 ldproxy 因收不到
//! `--ldproxy-linker <gcc>` 而 panic（官方 esp-idf-template 同款 build.rs）。
//!
//! 本工程无额外注入需求：只调用公用机制，不再各抄一份转发逻辑。
fn main() {
    rr3_build_support::rr3_espidf_link();
}
