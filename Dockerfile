FROM rust:1.99-slim-trixie AS build
WORKDIR /src
COPY . .
# the caches keep a rebuild after a small change short
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p omr-api && cp target/release/omr-api /omr-api

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /omr-api /omr-api
COPY LICENSE /LICENSE
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/omr-api", "health"]
ENTRYPOINT ["/omr-api"]
