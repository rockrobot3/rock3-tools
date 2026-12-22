# SPDX-License-Identifier: Apache-2.0
# rockrobot3-flasher：跨芯片平台烧录工具容器（S42-3）。
# 构建上下文由 ci/platform/flash-toolchain.sh 生成（含 rr3-flash 宿主二进制）。
FROM rust:bookworm

ARG ESPTOOL_URL
ARG ESPTOOL_SHA
ARG REEDSOLO_URL
ARG REEDSOLO_SHA
ARG RK_VER=1.32+git20210408.46bb4c0-3
ARG UTIL_VER=2.38.1-5+deb12u4

RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
      ca-certificates curl \
      "rkdeveloptool=${RK_VER}" "util-linux=${UTIL_VER}" \
      python3-bitstring python3-cryptography python3-ecdsa \
      python3-intelhex python3-serial python3-yaml; \
    test -n "${ESPTOOL_URL}" -a -n "${REEDSOLO_URL}"; \
    curl -fsSL -o /tmp/esptool.deb "${ESPTOOL_URL}"; \
    curl -fsSL -o /tmp/reedsolo.deb "${REEDSOLO_URL}"; \
    echo "${ESPTOOL_SHA}  /tmp/esptool.deb" | sha256sum -c -; \
    echo "${REEDSOLO_SHA}  /tmp/reedsolo.deb" | sha256sum -c -; \
    dpkg -i --force-depends /tmp/esptool.deb /tmp/reedsolo.deb || true; \
    test -x /usr/bin/esptool; \
    esptool version >/dev/null; \
    rm -f /tmp/esptool.deb /tmp/reedsolo.deb; \
    rm -rf /var/lib/apt/lists/*

COPY rr3-flash /usr/local/bin/rr3-flash
COPY 99-rockrobot3.rules /etc/udev/rules.d/99-rockrobot3.rules
RUN chmod 0755 /usr/local/bin/rr3-flash

ENTRYPOINT ["rr3-flash"]
