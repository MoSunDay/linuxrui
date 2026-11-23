# 2026-11-22 T6.1–T6.8 M4 基础设施：固定 VM / headless wrapper / 锁定构建 / 打包 / 供应链 / CI（补记）

- Commit: `03ce4c5`（T6.1）… `4b0824d`（T6.8），基线 `d9dca20`（T6.9a）；
  本条于 2026-11-24 T6.9 收尾批补记——这批提交当时只写了
  `docs/verification/` 与 evidence，未落 changelog
- Scope: `scripts/m4/`（vm-*.sh、m4-*.sh、idle-attribution.py、pkg-*.sh、
  sbom-gen.sh）、`scripts/headless-session.sh`、`.github/workflows/ci.yml`、
  `deploy/packaging/`、`docs/sbom/`、`.cargo/audit.toml`、`deny.toml`、
  `NOTICE`、`Cargo.lock`（url 2.5.8→2.5.9）

## What & Why

- **T6.1/T6.2 固定 VM**（§9.1、§12 第 9 项）：Debian 12 / Fedora 43
  cloud 镜像在 KVM 上以 systemd-run 单元常驻（普通后台进程会被工具调用
  回收）；NoCloud 种子必须挂 virtio 盘（cloud 内核无 AHCI/SATA）。
  `vm-lib.sh`/`vm-seed.sh`/`vm-boot.sh`/`vm-ssh.sh`/`vm-stop.sh`。
- **T6.3 统一 headless wrapper**：5 份 harness 的 sway 自举重复合并为
  `scripts/headless-session.sh`（hs_* 纯函数库，181 行），旧脚本薄委托
  （+100/−261，判定条件不变）；12 组 harness 复跑全 PASS。
- **T6.4 锁定构建**：`git archive HEAD` + vendor tarball 送入 VM，
  `cargo build --release --locked --offline`（首次 8m48s），
  `vm-build-vm.sh` 记录 sha256 + ldd 闭包。
- **T6.5 固定 VM 首轮量化**（evidence 0022）：§9.2 启动/PSS/循环/逐页
  行全 PASS；**10 min idle FAIL×2**（CPU 0.2120% / 唤醒 63.51/s），
  perf 归因到两条 50 ms 轮询（主循环 + notifyd ticker）→ 处置 D1a
  （事件化）于 2026-11-24 落地，见 `2026-11-24/t69-m4-closeout.md`。
- **T6.6 打包**：`pkg-build.sh`/`pkg-lib.sh`/`pkg-verify.sh` + 
  `deploy/packaging/`（deb/rpm、dbus service、icons、desktop）；
  deb 路径本机端到端验证，rpm 路径宿主无 rpmbuild 未测（exit 2 提示）。
- **T6.7 供应链**：cargo-audit rc=0（3 条上游钉死的豁免 + 7 条
  unmaintained 记录），cargo-deny ok，`docs/sbom/`（licenses 540、
  cargo-tree、native-libs）、NOTICE（Slint 选举 MIT OR Apache-2.0）。
- **T6.8 CI**：`.github/workflows/ci.yml` 三 job（test / supply-chain /
  no-x11-client），ubuntu-24.04 + toolchain 1.97.1 钉死。

## Evidence

- `docs/verification/2026-11-22-t61-vm-deb12.md`、`-t62-vm-fedora.md`、
  `-t63-headless-wrapper.md`、`-t67-supply-chain.md`
- `docs/evidence/0022-t65-fixed-vm-measures/`（suite 1/1b + idle 归因）、
  `docs/evidence/0023-t63-headless-wrapper/`
- `deploy/README.md`（打包/部署状态）、`docs/sbom/README.md`

## Notes

- 这批提交**从未推送**，CI 从未实际运行（见 T6.8 验证文档的等价命令）。
- T6.4 首轮 vendor tarball 由旧 vendor 目录派生，含陈旧条目；2026-11-24
  按 `Cargo.lock` 重新 `cargo vendor`（531 目录）并重建——T6.4 文档以
  重建为准。宿主 `~/.cargo/config.toml` 指向陈旧 vendor 目录，宿主侧
  cargo 命令须显式 `--config source.vendored-sources.directory=…`。
- `cargo fmt --all --check` 在基线 `d9dca20` 即不通过（rustfmt 1.9.0
  漂移 42 处），CI 首步会 FAIL——推送前需单独一笔 `cargo fmt --all`。
