FROM mcr.microsoft.com/devcontainers/rust:1-bookworm

# Avoid prompts during package installation
ENV DEBIAN_FRONTEND=noninteractive

# Install system dependencies + Node.js 22 via NodeSource
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    curl \
    && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y nodejs \
    && rm -rf /var/lib/apt/lists/*

# Switch to vscode user for cargo installs
USER vscode

# Add wasm target
RUN rustup target add wasm32-unknown-unknown

# Install Rust CLI tools
RUN cargo install --locked cargo-audit cargo-deny

WORKDIR /workspaces/transfigure
