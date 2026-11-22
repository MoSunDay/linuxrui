# 2026-11-22 T5.6 M3 收尾：§9.2 数值表固化 + 部署清单示例 + 全量回归（`v1.2.0-m3`）

- Commit: 本批（`v1.2.0-m3`）
- Scope: `scripts/m3-measure.sh`（新，~300 行三段测量）、
  `docs/m3-resource-limits.md`（新）、`deploy/`（新：desktop 文件 +
  sway autostart 示例 + README）、`docs/evidence/0021-t56-m3-closeout/`、
  `docs/verification/2026-11-22-t56-m3-closeout.md`、计划 §12 第 6 项勾稽

## What & Why

- 计划 §8 M3 行"补齐 M3 数值表 / wallpaper 未启用记 N/A 并关闭" +
  :323 §12 第 6 项：§9.2 settings 行全字段固化——warm P50/P95
  **45.273/50.222 ms**（预算 200/350）PASS、cold **224.508/282.120 ms**
  （预算 500/800）PASS、稳定 PSS **22.84 MiB**（Pss 23,391 kB，预算
  ≤70 MiB）PASS、退出回落（注入 Escape 清洁退出码 0 + 进程消失=回基线）
  PASS。30 样本 0 失败样本（150ms 沉降足够单例名释放）。
- 就绪口径如实分层：`SETTINGS_READY`=首帧 commit 后打出、单例名在
  map 前已取得 → **上界型代理**（M2 panel 令牌是下界型，两口径分开
  注记不混用）；runuser 包装基线 P50≈13.7–14.3ms 记录不扣除（M2 约定）。
- wallpaper/media-worker：**N/A + 发布关闭**——无代码路径、无资源声明、
  无可测对象（计划 §8"未交付为 N/A 且发布关闭"、§9.3"未启用为 N/A"），
  后续启用须先补 §9.3 实测；这是"未启用"记录，不是放宽。
- `deploy/`（§10.3）：`m0-settings.desktop`（desktop-file-validate 通过；
  icon 策略明确 TBD M4）、sway autostart 示例（**单一参考启动路径**=
  sway `exec m0-panel`，settings/launcher 按需）、README（翻译=编译内置
  en+zh_CN catalog、不 ship .mo、`M0_LANG` 覆盖）。
- 依赖闭包观测：release m0-settings **3,124,560 B**（ldd 仅
  xkbcommon/gcc_s/libc）；m0-panel 3,363,936 → 3,771,936 B（+408 kB =
  T5.1–T5.5 功能对应）；`Cargo.lock` 538 → 540 仅新增两个自有 crate，
  **外部依赖包零新增**。
- 全量回归 0021 全 PASS：workspace 374 测试/25 二进制（m0-launcher
  单例 flake 一次、重跑过、两跑留档，M2 notify S3 同款处置）+ 9 个
  harness（T2.2/tasklist/sni/menu/notify/t53/t54×4/m3-fault×4/
  m3-harness×5）。menu/notify 在 PASS 之后的清理段被外层 timeout 收割
  （共享宿主清理慢），断言与证据完整。

## Evidence

- `docs/evidence/0021-t56-m3-closeout/`：m3-numbers/s1|s2|s3（samples+
  summary+verdict）、binary-deps.txt、m3-settings.sha256、
  run-{panel-regress,tasklist,sni,menu,notify,t53-ink-audit,t54-settings,
  m3-fault-matrix,m3-harness}、workspace-test.txt（+flake 首跑注记）、
  verdict.txt（逐 harness PASS/FAIL 单文件）
- `docs/m3-resource-limits.md`、`deploy/*`、
  `docs/verification/2026-11-22-t56-m3-closeout.md`

## Notes

- M3 顺延项（M4 gate）：固定 VM 复测全部启动行（共享宿主偏离沿
  M1/M2 分级口径）；settings 逐页（诊断页打开态）PSS 明细；desktop
  icon 策略。
- `m3-measure.sh` 复现要点：settings 浮动窗需 `for_window
  [app_id="m0-settings"] floating enable`（t54/t55 同款；本机 sway 1.7
  下固定尺寸 toplevel 不浮动时连接被断（app 侧 EPIPE），t54 起全部
  harness 均浮动该窗）；其余沿 m2-measure.sh 约定（held sway+bus、
  2ms 轮询、按 comm 杀真身）。
