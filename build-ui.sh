#!/bin/sh
# Builds the Rust UI into docs/pkg, which is committed so GitHub Pages needs no build step.
# Needs: rustup target add wasm32-unknown-unknown; cargo install wasm-bindgen-cli --version 0.2.131
set -e
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown --manifest-path ui-rs/Cargo.toml
wasm-bindgen --target web --weak-refs --no-typescript --remove-name-section --remove-producers-section --out-dir docs/pkg ui-rs/target/wasm32-unknown-unknown/release/vion_ui.wasm
if command -v wasm-opt >/dev/null; then wasm-opt -Os --all-features docs/pkg/vion_ui_bg.wasm -o docs/pkg/vion_ui_bg.wasm; fi
