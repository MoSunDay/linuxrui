# 2026-12-06 真机人工 gate G1–G6「豁免」→「已执行」：发布者 tag 后真机执行并签字（声明式、无留档）

- Commit: 本文件所在提交（纯文档，无代码改动；tag `v1.3.0-m4` → `9211c90` 不动，发布代码
  仍为 `221a47d`）。前置 `f21bd43`（9 文件文档批，CI run #17 三 job 全绿，
  https://github.com/MoSunDay/linuxrui/actions/runs/47644034505）。签字单
  `docs/verification/real-session-gate.md`。
- Scope: `f21bd43` 改 9 份文档（签字单、release notes、VM 对照判读、两份 2026-12-06 changelog、
  plan §12 #9、t69 / t70 / ci-first-run-fix 各一处追加注）+ 本记录；无 `crates/`、脚本、CI、
  evidence 0027/0028 改动（`sha256sum -c` 编辑前后一致）。

## What & Why

- **动机**：发布者明示「真机人工 gate G1–G6『豁免』→『已执行』」。打 tag 时（2026-12-06）本单按
  发布者豁免关闭前置 #3；tag 后发布者在真机执行 G1–G6 并签字。
- **做法**：
  - 签字单：状态 / 执行者改「已执行」（MoSunDay，2026-12-06，tag 后）；§2 前置 1–4 按发布者
    声明勾选、第 5 条基线输出标「未留档」；§3 注明未建 `docs/evidence/2026-12-06-real-session/`；
    §5 结果表 G1/G3/G4/G5/G6 `PASS`、G2 `N/A`（无 a11y 桥，§7 第 2 条）、证据列显式为空；
    §6 改为「执行记录与例外」——§6.1 记录对判定规则第 3 条（无证据按未执行处理）的显式例外
    与签字，§6.2 原豁免记录原文保留。
  - release notes：状态段 #3 / 已知限制 / 文末清单 #3 三处同步——保留「打 tag 时未执行」的
    时间语义，追加 tag 后执行；已知限制改为「已执行但无留档」，并明写缩放（HiDPI scale）不在
    G1–G6 任何一项内、仍无人工验证记录。
  - VM 对照判读：#3 引用改历史语义 + 「本次 VM 走查不是其证据」；「唯一未关闭项」改已关闭。
  - 两份 2026-12-06 changelog：Notes 加 dated 补记 + 顺延条追加「后续已关闭」，发布时点原文不改。
  - plan §12 #9、t69 §4、t70 §1/§12、ci-first-run-fix §9：带日期追加「gate 部分关闭」，各项仍
    不勾选（Fedora 套件 / wlroots 0.16 顺延）。
- **结果**：三份当前状态文档 grep「未执行 / 豁免」仅剩规则原文与「打 tag 时」历史引用；
  9 文件均 ≤ 338 行；CI run #17（`f21bd43`）`test` / `supply-chain` / `no-x11-client` 三 job success。

## Evidence

- 远端 CI run #17（`f21bd43`，2026-12-06T11:29:00Z 起）：三 job success（GitHub REST API，未认证）。
- 本提交前宿主门禁（rustc 1.97.1，`--locked --config
  source.vendored-sources.directory="/data/caches/vendor-m4"`，热 target）：
  `cargo build --workspace` exit 0；`cargo clippy --workspace --all-targets -- -D warnings` exit 0、
  0 warning；`cargo test --workspace` 26 个 test result 行合计 **378 passed / 0 failed / 1 ignored**
  （与 release notes 基线一致）。
- 0027 / 0028 evidence `sha256sum -c sha256.txt` 通过（编辑前后各一次）。
- 真机执行本身**无留档**（无截图 / journal / 环境基线），见签字单 §6.1。

## Notes

- **声明式签字的边界**：仓库内不存在 G1–G6 的执行证据，§5 的 `PASS` / `N/A` 均为发布者声明的
  转录，本记录与签字单都不暗示有文件证据；若后续补齐真机截图 / `journalctl` 输出，建
  `docs/evidence/<date>-real-session/` + `sha256.txt` 后关闭 §6.1 例外。
- **推定项**（需发布者核对）：G3 按「六项全部已执行」记 `PASS`（第二输出形态未留档）；§2 前置
  1–4 由「已执行」推定满足；执行日期 2026-12-06（tag 后）按环境日期与 tag 时文档状态推定。
- **环境注意**：宿主默认 source replacement 指向 `/data/caches/vendor-m0`（11-18，route A 之前，
  无 `mio` / `socket2` / `wasi`），对当前 Cargo.lock 直接 `cargo build` 报「no matching package
  named mio」；须按 t70 §2 的约定加 `--config source.vendored-sources.directory="/data/caches/vendor-m4"`
  （该目录用 `name-version` 命名，含三 crate）。
- 顺延（未做、不伪称）：HiDPI scale 人工验证、Fedora 原生构建/验收、wlroots 0.16 验证。
