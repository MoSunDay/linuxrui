# T6.3 统一 headless wrapper — 全量复跑（2026-11-22）

重构：scripts/headless-session.sh(新增,181 行) 替换 5 脚本重复自举；git diff --stat：5 files, +100/-261。

| harness | verdict | 输出 |
| --- | --- | --- |
| run | PASS | /data/caches/m4/t63/run |
| panel | PASS | /data/caches/m4/t63/panel |
| m2-tasklist | PASS | /data/caches/m4/t63/m2-tasklist |
| m2-sni | PASS | /data/caches/m4/t63/m2-sni |
| m2-menu | PASS | /data/caches/m4/t63/m2-menu |
| m2-notify | PASS | /data/caches/m4/t63/m2-notify |
| launcher | PASS | /data/caches/m4/t63/launcher |
| m3 | PASS | /data/caches/m4/t63/m3 |
| fault-matrix | PASS | /data/caches/m4/t63/fault-matrix |
| t53-ink | PASS | /data/caches/m4/t63/t53-ink |
| t54 | PASS | /data/caches/m4/t63/t54 |

cargo test --workspace --locked: 374 passed / 0 failed / 1 ignored (25 suites)
