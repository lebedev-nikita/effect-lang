set dotenv-load

[private]
default:
    @just --list --unsorted

# Install dependencies from the lockfile.
install:
    vp install

# Build the compiler to WebAssembly for the content mapper and the Vite plugin.
wasm:
    cargo build -p effect_lang_wasm --target wasm32-unknown-unknown --release
    mise x -- wasm-bindgen --target nodejs --out-dir packages/wasm/dist target/wasm32-unknown-unknown/release/effect_lang_wasm.wasm

# Print the TypeScript generated for a .effect file.
emit file *args:
    cargo run -q -p effect_lang_cli -- emit {{ file }} {{ args }}

# Type-check the test fixtures through the content mapper.
typecheck: install wasm
    vp exec tsc -p tests --runExternalCode --pretty false

# Run the Rust tests, type-check the fixtures through the content mapper, and run them.
test: wasm install
    cargo test --workspace
    vp exec tsc -p tests --runExternalCode --pretty false
    vp test

# Regenerate the tree-sitter parser after changing editors/tree-sitter-effect/grammar.js.
grammar: install
    cd editors/tree-sitter-effect && ./node_modules/.bin/tree-sitter generate

# Check that the grammar parses every fixture without errors.
[script("bash", "-euo", "pipefail")]
grammar-test: install
    cd editors/tree-sitter-effect
    status=0
    for f in ../../tests/fixtures/*.effect ../../tests/type-errors/*.effect; do
      if ./node_modules/.bin/tree-sitter parse "$f" | grep -qE "ERROR|MISSING"; then
        echo "parse errors in $f"; status=1
      fi
    done
    exit $status

# Build the VS Code extension package.
vscode: install
    cd editors/vscode && vp run build && vp exec vsce package --no-dependencies

# Build the Zed extension to check that it compiles.
zed:
    cargo build --manifest-path editors/zed/Cargo.toml --target wasm32-wasip2 --release

# Build the example library from .effect files and import it as a consumer would.
example: install wasm
    cd examples/library && vp run build && node +check.ts

# Format .effect files in place.
fmt:
    cargo run -q -p effect_lang_cli -- fmt tests/fixtures/*.effect tests/type-errors/*.effect examples/library/src/*.effect
    cargo fmt --all

# Check formatting, lints and types.
check: install
    cargo run -q -p effect_lang_cli -- fmt --check tests/fixtures/*.effect tests/type-errors/*.effect examples/library/src/*.effect
    cargo fmt --all --check
    cargo clippy --workspace -- -D warnings
