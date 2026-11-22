# T6.7 供应链：审计/许可证/SBOM/NOTICE（§12 第 10 项）

日期：2026-11-22 · 证据 docs/sbom/、.cargo/audit.toml、deny.toml、NOTICE

## 结论

**PASS**：锁定依赖集（Cargo.lock 为准）内无未豁免已知漏洞、无许可证冲突、
无未申报来源仓库；url 的 RUSTSEC-2026-0592 已通过 2.5.8→2.5.9 升级修复。

## cargo-audit（0.23.0，--no-fetch，本地 advisory-db 克隆）

- `audit --db …/advisory-db --no-fetch --file Cargo.lock` → rc=0，
  7 条 unmaintained 警告（bincode、chrono、pin-utils、ttf-parser、
  zbus_names、zvariant+derive/zvariant_derive）全部为「无修复版本可用」
  的上游停滞告警，记录在案、随依赖升级复查。
- 修复项：url 2.5.8 → **2.5.9**（RUSTSEC-2026-0592；运行时路径
  zbus 5.19.0 / zvariant url feature）。Cargo.lock 已更新；发布产物
  需在锁定重建后生成（T6.4 VM 重建）。
- 3 条豁免（.cargo/audit.toml，暴露面分析见该文件注释）：
  - RUSTSEC-2026-0195/-0194（quick-xml 0.37.5）：仅经 wayland-scanner
    0.31.7 构建期 proc-macro 解析 vendored 校验和 XML，无不可信输入；
  - RUSTSEC-2026-0186（memmap2 0.8.0 unsound）：仅 xkbcommon 0.7.0
    对合成器提供的受信 fd 做 keymap mmap，不属攻击面场景。

## cargo-deny（0.22.0，--config deny.toml check）

- bans / licenses / sources：**ok**（无重复版本违规、无许可证缺失、
  来源全部 crates.io+registry 白名单）。
- wildcards=warn：cargo-deny 0.22 对无 version 字段的 workspace path
  依赖报 wildcard；M4 保留（保证构建产物↔commit 可追溯），发布前补
  version pin（后续项）。

## 许可证清单与 NOTICE

- 依据 Cargo.lock 逐 crate 生成 docs/sbom/licenses.txt：vendored 531 +
  workspace 9 = **540**（vendor-m0 目录另有 1010 条过期项，不随发布，
  以 Cargo.lock 为准）。
- Slint 1.18.1 三重许可（GPL-3.0-only OR … royalty-free terms OR
  MIT OR Apache-2.0 之适用分支）×13 crate：**选举 MIT OR Apache-2.0**，
  记录于 docs/adr/0012-slint-license-election.md；r-efi 5.3.0/6.0.0
  同构三重（选举 MIT 分支，仅 UEFI target 可达）；锁定集内无 MPL。
- NOTICE（75 行）：产物内随包分发声明——workspace 9 crate 清单、
  Slint 选举说明与 13 crate、动态库闭包（native-libs.md）。

## SBOM 产物（docs/sbom/，sbom-gen.sh 可再生成）

- licenses.txt（540 行级清单）· cargo-tree.txt（1161 行，-e
  features,normal,build）· native-libs.md（ldd 闭包，无 X11 client、
  无 GPU 默认拉入）· README.md（索引与再生成命令）。

## CI 等价命令（T6.8 复用）

```sh
cargo audit --file Cargo.lock        # 豁免策略 .cargo/audit.toml
cargo deny --config deny.toml check  # bans/licenses/sources
gitleaks detect --no-git -s .        # 8.30.1，无命中（T6.6 验证）
```
