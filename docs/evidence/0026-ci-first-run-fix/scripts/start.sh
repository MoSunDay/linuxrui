#!/bin/bash
# Launch the clean-room CI reproduction under a transient systemd unit (survives the tool call).
docker rm -f ci-repro >/dev/null 2>&1
exec docker run --rm --name ci-repro \
  -v /data2/linuxrui:/src:ro \
  -v /data/caches/vendor-m4:/vendor:ro \
  -v /data/caches/.rustup/toolchains/1.97.1-x86_64-unknown-linux-gnu:/sysroot:ro \
  -v /data/caches/ci-repro/target:/target \
  -v /data/caches/ci-repro/out:/out \
  docker.m.daocloud.io/library/ubuntu:24.04 bash /out/run.sh
