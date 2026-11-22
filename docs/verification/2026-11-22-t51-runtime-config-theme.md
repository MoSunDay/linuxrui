# T5.1 验证：运行时配置接线（主题/几何/config-core 融入 panel+launcher）

日期：2026-11-22 · 代码工作区 `/data2/linuxrui`（T5.1 批次，未提交）
· 任务：config-core 运行时接线、主题令牌抽取、panel 高度/位置配置驱动、
sway 无头三态 harness

## 结论

三态 harness 全 PASS（light/corrupt/future），launcher token 方案端到端
正确，配置驱动的几何（bottom + 56px）经像素审计验证；三个包单测全绿，
release 构建绿。

## 1. 单元/集成测试

命令：`cargo test --offline -p config-core -p m0-panel -p m0-launcher`

- config-core：16 passed（含新增 `default_path_prefers_m0_config_then_xdg_then_home`
  查表优先级、`fallback_kind_maps_every_variant_to_a_stable_token` 全变体映射、
  默认值断言更新 Top/42）。
- m0-panel：84 passed（render 全部改吃 Palette 后原断言不变语义复跑 + 新增
  light 上色、anchor/token 纯函数测试）。
- m0-launcher：100 passed（接线无回归）。
- `cargo build --offline --release -p m0-panel -p m0-launcher`：Finished。

## 2. sway 无头三态 harness（`scripts/sway-headless-m3.sh`）

命令（root）：`scripts/sway-headless-m3.sh <release>/m0-panel /tmp/t51-harness all`

| 状态 | 期望 | 实测 |
| --- | --- | --- |
| light（`schema_version=1`+`theme="light"`） | `CONFIG_LOADED … theme=light`，顶 42 行浅底 >1000px、暗底≈0、accent 行在 | light_px=23788 dark_px=0 accent_px=640 → **pass** |
| corrupt（坏 TOML） | `CONFIG_FALLBACK kind=parse`，默认暗底，存活≥1.5s | dark_px=23784 light_px=0 alive=yes → **pass** |
| future（`schema_version=99`） | `CONFIG_FALLBACK kind=future`，默认暗底，文件 sha256 不变 | dark_px=23792 alive=yes readonly=ok → **pass** |

判定行原文见 `docs/evidence/0016-t51-config-wiring/summary.txt`；截图逐点
抽验：light 行 5 为 (245,246,248)，corrupt/future 为 (22,24,29)。
审计细节：暗底"近零"检查用 tol 6——light 主题文字 ink (29,33,38) 落在暗底
tol 10 邻域内，tol 6 仍能整条捕获未换主题的暗条（未换色时实测 2.3 万+ px）。

## 3. 几何与 token 的手工端到端补验（harness 未覆盖面）

- bottom+56px 完整 `[panel]` 段：`CONFIG_LOADED … theme=auto`，截图底部
  56 行暗底 8086 采样 px、上一行 0、顶部 0，accent 在条面底缘 → 高度与
  底锚均由文件驱动（`docs/evidence/0016-t51-config-wiring/geometry-bottom-56/`）。
- `position="left"`：`CONFIG_FALLBACK kind=unsupported_position` 后正常画
  顶栏（top-strip 5844 dark px），无崩溃。
- m0-launcher（无合成器，token 在表面创建前打印）：valid →
  `CONFIG_LOADED … theme=dark`；corrupt → `CONFIG_FALLBACK kind=parse`；
  future → `CONFIG_FALLBACK kind=future`；`$M0_CONFIG` 覆盖
  `$XDG_CONFIG_HOME` 优先级生效（theme=light 且路径指向 override 文件）。

## 4. 只读保护

future 态 sha256 before/after 一致（readonly=ok）；panel/launcher 均无
save 路径，config-core `save` 本就拒写 future 版本（既有单测）。

## 5. 偏差与备注

- `[panel]` 段存在时字段须齐全（缺 `modules` → parse 回落）：T5.0 严格
  schema 语义，本批未放宽，配置文档按段写全即可（save 产物即为全量）。
- `cargo fmt --check`：仓库未配置 rustfmt.toml，且当前工具链 rustfmt 1.9
  对存量 lifecycle.rs/tasklist.rs/m2-toplevel-client.rs 在 HEAD 即报 diff；
  本批触及文件已按 fmt 对齐（render.rs 799 行守住 ≤800 限制）。
