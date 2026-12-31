# Linux の配布版を組み立てる場所。古めの Ubuntu 22.04 にして、glibc 2.35 以上のどのディストリビューションでも動くようにする
FROM ubuntu:22.04
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq build-essential cmake clang libclang-dev git curl ca-certificates pkg-config patch python3 libgtk-3-dev libwebkit2gtk-4.1-dev libasound2-dev rpm zstd libarchive-tools dpkg-dev
