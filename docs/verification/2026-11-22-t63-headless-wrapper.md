# T6.3 统一 headless wrapper（§12 第 9 项 ½）

日期：2026-11-22 · 证据 docs/evidence/0023-t63-headless-wrapper/

## 结论

**PASS**：5 份 sway headless 会话自举（tmpdir/XDG、as_user root 分叉、
pixman+headless 环境、sway 启动/socket 等待/WL_SOCK 发现、pkill 清理）
合并为 `scripts/headless-session.sh`（181 行，纯函数库：hs_init/
hs_as_user/hs_start/hs_register_pids/hs_register_comms/hs_stop/hs_shot，
提供旧变量名兼容别名），5 个旧脚本改薄委托（+100/−261，测试逻辑与
判定条件逐字不变），全量复跑不回归：

- `cargo test --workspace --locked`：374 过 / 0 挂 / 1 ignore（25 suites）
- harness 12 组全 PASS：run/panel/m2×4（S1–S11）/launcher（A–I）/
  m3×5/fault-matrix×4/t53/t54（输出 /data/caches/m4/t63/，摘要入 0023）

注记：run.sh 判定 grep 窗口标题属 m0-prototype，用预编译 m0-prototype
复跑 PASS（m0-settings 无此标题，非回归）；m3 补一行 `chown cfg`
（hs_init 在写 config 前 chown，原子换肤需目录可写）；m1/m2/m3-measure.sh
的自举块不在本任务 5 脚本清单，未触碰（后续合并候选）。

CI 等价命令（T6.8 将复用）：`bash -n scripts/*.sh` +
`cargo test --workspace --locked` + 12 组 harness。
