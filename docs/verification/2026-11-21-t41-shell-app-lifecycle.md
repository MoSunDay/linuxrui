# T4.1 验证：shell-app 生命周期决策层 + zbus 翻转预算复审

- Commit: `0727039`（tag `v0.9.0-t41`）
- 代码: `crates/m0-panel/src/lifecycle.rs`（纯决策层，13 单测）、
  `crates/m0-panel/Cargo.toml`（zbus 翻转）、`plans/...md` §12 勾稽 1–4+7½
- 决策与预算表: ADR 0009（含完整量测口径与原始数据指引）

## 验证结论

| 项 | 结果 | 证据 |
|---|---|---|
| 生命周期单测（宽限/撤销/退栈/崩溃重激活/断连） | 13/13 PASS | `cargo test -p m0-panel`（37 tests 绿） |
| zbus 翻转：lockfile 新包 | 0（1 行 diff，仅依赖边） | `docs/evidence/0010-t41-zbus-budget.txt` |
| zbus 翻转：闭包 ⊆ launcher-dbus 已 vendor 闭包 | 0 越界 crate | 同上 |
| 翻转真实成本（launcher default vs dbus 实链） | +476,416 B（+2.93%） | 同上 |
| warm 启动（30× `--help` 中位） | 2.85→2.77 ms（噪声内） | 同上 |
| sway-headless 回归 | PASS（pixel audit 全 True） | `docs/evidence/0010-t41-panel-regress/` |

## 复验命令

    cargo test -p m0-panel --offline --locked
    scripts/sway-headless-panel.sh <release m0-panel> <outdir>

注：`Exited` 为终态、断连/停机覆盖所有相位、 oversized tick 钳制
（TICK_MAX 250ms）均为单测直接断言；接线发生在 T4.5（ADR 0009 #2）。
