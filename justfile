set dotenv-load

[private]
default:
    @just --list --unsorted

# Install dependencies from the lockfile.
install:
    vp install

# Build the compiler to WebAssembly for the content mapper and the Vite plugin.
wasm:
    cargo build -p tse_wasm --target wasm32-unknown-unknown --release
    wasm-bindgen --target nodejs --out-dir packages/wasm/dist target/wasm32-unknown-unknown/release/tse_wasm.wasm

# Print the TypeScript generated for a .effect file.
emit file *args:
    cargo run -q -p tse_cli -- emit {{ file }} {{ args }}

# Type-check the test fixtures through the content mapper.
typecheck: install wasm
    vp exec tsc -p tests --runExternalCode --pretty false
