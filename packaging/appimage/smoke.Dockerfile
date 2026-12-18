FROM ubuntu:22.04

RUN apt-get update -qq \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
       appstream desktop-file-utils libasound2 libegl1 libfontconfig1 libgl1 libgl1-mesa-dri \
       libxcursor1 libxi6 libxrandr2 xdotool xvfb \
    && rm -rf /var/lib/apt/lists/*

COPY smoke_test.sh /usr/local/bin/mukyu-appimage-smoke-test
USER 65534:65534
WORKDIR /tmp
ENTRYPOINT ["bash", "/usr/local/bin/mukyu-appimage-smoke-test"]
