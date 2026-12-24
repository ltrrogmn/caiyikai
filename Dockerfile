FROM rust:1.82-slim AS builder
WORKDIR /app
COPY Cargo.toml ./
COPY crates ./crates
COPY apps/desktop-mobile/src-tauri/Cargo.toml ./apps/desktop-mobile/src-tauri/Cargo.toml
RUN mkdir -p apps/desktop-mobile/src-tauri/src && echo "fn main(){}" > apps/desktop-mobile/src-tauri/src/main.rs
RUN cargo build --release --bin erp-server

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=builder /app/target/release/erp-server /usr/local/bin/erp-server
COPY ui /app/ui
EXPOSE 8787
ENV ERP_DB_PATH=/data/chunjiang_erp.db
ENV ERP_BACKUP_DIR=/data/backups
ENV ERP_UI_DIR=/app/ui
ENV ERP_PORT=8787
VOLUME ["/data", "/app/ui"]
CMD ["erp-server"]
