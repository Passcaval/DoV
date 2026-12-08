# Stage 1: Build static React frontend
FROM node:22-slim AS frontend-builder
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json* ./
RUN npm ci || npm install
COPY frontend/ ./
RUN npm run build

# Stage 2: Build Rust backend (release)
FROM rust:1-bookworm AS backend-builder
WORKDIR /app/backend
COPY backend/Cargo.toml backend/Cargo.lock* ./
COPY backend/migrations ./migrations
COPY backend/src ./src
RUN cargo build --release

# Stage 3: Minimal runtime image (Debian Bookworm Slim + poppler-utils for pdftotext)
FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates poppler-utils tzdata && \
    rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=backend-builder /app/backend/target/release/docvault /app/docvault
COPY --from=frontend-builder /app/frontend/dist /app/static

RUN mkdir -p /app/data/blobs /app/data/thumbs /app/data/tmp
ENV LISTEN_ADDR=0.0.0.0:8080
ENV STORAGE_DIR=/app/data
ENV STATIC_DIR=/app/static

EXPOSE 8080
CMD ["/app/docvault"]
