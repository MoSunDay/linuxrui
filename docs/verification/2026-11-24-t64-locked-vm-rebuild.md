# T6.4 锁定离线重建：vendor 重打包 + 固定 Debian 12 VM 内 `--locked --offline` release 构建

日期：2026-11-24（T6.9 收尾批 I0.3/I2b）· 代码 `1f6dcd5`（含 D1a `7e3a878`）
· 计划 §10.2「CI/打包统一使用 --locked」、§9.1「release profile 固定」
· 证据 `docs/evidence/0024-t69-suite2/`（vendor + 构建日志/sha256）

## 结论

**PASS**：按 `Cargo.lock` 重新 `cargo vendor`（531 目录 = 540 锁定包 − 9
workspace crate，cargo 1.97 无版本号目录布局），宿主 `cargo check --locked
--offline` 对新目录 EXIT=0；固定 VM `m4-vm-deb12` 内 `cargo build --release
--locked --offline` 于 `git archive 1f6dcd5` 上 8m 10s 完成，三产物 sha256
留档；ldd 闭包与 suite 1 构建逐字节一致（无新动态库）。

## 1. vendor 重打包（宿主，联网仅取 index）

| 项 | 值 |
| --- | --- |
| 命令 | `cargo vendor --locked --config source.vendored-sources.directory=/data/caches/vendor-m4 /data/caches/m4/vendor-new/vendor-m0` |
| 目录数 | **531**（`.cargo-checksum.json` 计数）；旧 tar 1010 条（含陈旧版本，不随发布） |
| 宿主校验 | `cargo check --workspace --all-targets --locked --offline`（source 替换指向新目录）`Finished dev … 1m 26s`，CHECK_EXIT=0 |
| tarball | `/data/caches/m4/vendor-m0.tar.gz` 85,519,269 B，sha256 `712eb8fcc696030d381e0f4eedf3ba12ec38bcf74f9c0b8b95c28e8f669709cc`（旧包保留为 `vendor-m0.stale-20261122.tar.gz`，118,597,968 B） |

`--offline` 直接 vendor 会失败（"no matching package named xkbcommon"：
本地 index 缺条目），因此仅此一步联网取 index，内容仍由 `--locked` 钉死。
宿主 `~/.cargo/config.toml` 把 crates-io 替换到**陈旧**的
`/data/caches/vendor-m0`，宿主侧任何 cargo 命令都须显式
`--config 'source.vendored-sources.directory="/data/caches/vendor-m4"'`。

## 2. VM 内构建（`scripts/m4/vm-build.sh deb12` → 单元 `m4-build-deb12`）

| 项 | 值 |
| --- | --- |
| 源 | `git archive HEAD`（`1f6dcd5`）→ `/data/caches/m4/src.tar`（不依赖工作树状态） |
| 工具链 | rustc 1.97.1 (8bab26f4f 2026-07-14) / cargo 1.97.1 (c980f4866 2026-06-30)，`rust-toolchain.toml` 同版 |
| 命令 | `cargo build --release --locked --offline`（`.cargo/config.toml` 由脚本生成，指向 `/home/m4/build/vendor-m0`） |
| 耗时 | 2026-11-23T23:15:00Z → 23:23:11Z；`Finished release in 8m 10s`（real 8m11.057s，user 22m44s，sys 1m03s） |
| 对照 | 11-22 首次锁定构建（`cdaef17`，旧 vendor 包）8m48s |

产物 sha256（`vm-build-vm.sh` 内 `sha256sum`，拉回后 `vm-pull.sh` 二次校验一致）：

| 产物 | sha256（`1f6dcd5`） | suite 1（`d9dca20`，out-deb12.suite1/） |
| --- | --- | --- |
| m0-launcher | `9909786001211e11942d647c03ce8b5aa1f1d55a4a59f75bd25c38a25377d6d9` | `8423309f…` |
| m0-panel | `3668f937d12d10dee5a4ef563958eae31b2aca05869dfd6aab8bec88ee4887df` | `794d699b…` |
| m0-settings | `a737f4d06c3098b3846d42175884a454700b93eb4310ae4801255b36ef3fe230` | `8fdeedfd…` |

三产物随 D1a 全部变化（panel 直接改动；launcher/settings 经 workspace
内 config-core/m0-panel 共享 crate 依赖图与 `git archive` 的时间戳/路径
差异重建，属预期）。

状态注（2026-11-25，T7 D1 route A）：`vm-build-vm.sh` 不再单次
`cargo build --workspace`，改为 `-p m0-panel` / `-p m0-settings` /
`-p m0-launcher` 三次调用（同一 `--release --locked --offline`）——
cargo 在一次调用内统一全部成员的 feature，panel 的 zbus `tokio` feature
会连带塞给不用它的 settings/launcher（ADR 0013）。逐包构建 4m05s +
1m15s + 3m51s = 9m11s；首次 T7 单次 workspace 构建为 8m23s（其 panel
亦被统一了 launcher/settings 的依赖 feature，产物不同）。vendor 包更新为
`vendor-m4.tar.gz`（含 tokio 闭包 +3 crate）。见
`docs/evidence/0025-t70-m4-closeout/`。

## 3. 依赖闭包（§10.2 `ldd` 每个发布可执行文件）

拉回 `ldd-all.txt` 与 suite 1 构建的 `out-deb12.suite1/ldd-all.txt`
闭包集合一致（`diff` 去地址后为空；文件级 `cmp` 不逐字节相同，仅 ASLR
加载地址列不同）。闭包：launcher → libxkbcommon、
libfontconfig（及其 libfreetype/libexpat/libz/libpng16/libbrotli*）、
libm/libgcc_s/libc；panel → 仅 libgcc_s/libc；settings → libxkbcommon +
libgcc_s/libc。**无 X11 client 库**（libxkbcommon 为 Wayland 必需，非 X11）。

## 4. 流程修正（脚本）

- `vm-build.sh` 不拉回产物（原注释声称拉回）；拉回独立为
  `scripts/m4/vm-pull.sh`（三产物 + `ldd-all.txt`，两侧 sha256 校验，
  与测量套件互斥执行以免 scp I/O 扰动 §9.1 数字）。
- 构建日志 `/data/caches/m4/logs/build-deb12.log`（宿主侧，`BUILD-VM-DONE` /
  `BUILD-ORCHESTRATION-DONE rc=0`）。

## §12 勾稽

第 8 项「固定 fixture/cold runner 执行…依赖观测」的构建侧前提：发布
二进制 = 锁定源 + 锁定依赖 + 固定工具链 + 固定 VM，可复现（vendor sha256 +
src.tar + 8m10s）。第 10 项 SBOM/NOTICE 所依赖的 `Cargo.lock` 集合不变
（Cargo.lock 字节与 `d9dca20` 一致）。
