# Build from repository root:
#   docker build -f wkx/Dockerfile .
ARG BUILD_FROM=ghcr.io/home-assistant/amd64-base-debian:bookworm
ARG DOTNET_SDK_IMAGE=mcr.microsoft.com/dotnet/sdk:11.0-preview

FROM --platform=$BUILDPLATFORM node:22-bookworm-slim AS web-builder
WORKDIR /src/web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-bookworm AS rust-builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
COPY --from=web-builder /src/web/dist ./web/dist
RUN cargo build --release --bin wkx

FROM ${DOTNET_SDK_IMAGE} AS dotnet-builder
ARG TARGETARCH
WORKDIR /src
COPY dca-host/ ./dca-host/
RUN case "${TARGETARCH}" in \
      amd64) RID="linux-x64" ;; \
      arm64|aarch64) RID="linux-arm64" ;; \
      *) echo "Unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac && \
    dotnet publish dca-host/Wkx.DcaHost/Wkx.DcaHost.csproj \
      -c Release \
      -r "${RID}" \
      --self-contained true \
      -o /out/dca-host && \
    mkdir -p /out/dca-host/shims && \
    find dca-host/shims -path "*/bin/Release/net11.0/*.dll" ! -path "*/ref/*" -exec cp {} /out/dca-host/shims/ \;

FROM ${BUILD_FROM}
ARG BUILD_ARCH
ARG BUILD_VERSION=0.1.0

RUN apt-get update && \
    apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      jq \
      libicu72 \
      libssl3 && \
    rm -rf /var/lib/apt/lists/*

COPY --from=rust-builder /src/target/release/wkx /usr/local/bin/wkx
COPY --from=dotnet-builder /out/dca-host /opt/wkx/dca-host
COPY wkx/rootfs/usr/local/bin/run.sh /usr/local/bin/run.sh

RUN chmod +x /usr/local/bin/wkx /usr/local/bin/run.sh /opt/wkx/dca-host/Wkx.DcaHost

ENV WKX_PORT=8099 \
    WKX_DB=/data/wkx.db \
    WKX_ENABLE_DCA_HOST=true \
    WKX_LOG_LEVEL=info

LABEL \
  io.hass.name="wkx — KNX Engineering & Commissioning" \
  io.hass.description="Self-hosted KNX engineering, parameter editing, DCA runtime, and commissioning UI" \
  io.hass.arch="${BUILD_ARCH}" \
  io.hass.type="addon" \
  io.hass.version="${BUILD_VERSION}"

ENTRYPOINT ["/usr/local/bin/run.sh"]
