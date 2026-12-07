set dotenv-load

# The built command. A clean install links no bin for it, because it is built after the install.
effect_lang := "node packages/core/dist/bin/effect-lang.js"

[private]
default:
    @just --list --unsorted

# Install dependencies from the lockfile.
install:
    vp install

# Build the compiler to WebAssembly: @effect-lang/core, which every package loads.
wasm:
    cargo build -p effect_lang_wasm --target wasm32-unknown-unknown --release
    mise x -- wasm-bindgen --target nodejs --out-dir packages/core/wasm target/wasm32-unknown-unknown/release/effect_lang_wasm.wasm
    # wasm-bindgen writes CommonJS, and the rest of the package is ES modules.
    echo '{ "type": "commonjs" }' > packages/core/wasm/package.json

# Build the packages written in TypeScript to JavaScript in their dist: Node does not run TypeScript from node_modules.
[script("bash", "-euo", "pipefail")]
packages: install wasm
    for p in core vite-plugin; do
      rm -rf "packages/$p/dist"
      vp exec tsc -p "packages/$p/tsconfig.build.json" --pretty false
    done
    # A package manager marks a bin executable when it installs the package; the workspace links it as it is.
    chmod +x packages/core/dist/bin/effect-lang.js

# Print the TypeScript generated for a .effect file; --map also prints the span map.
emit file *args: packages
    {{ effect_lang }} emit {{ file }} {{ args }}

# Type-check the test fixtures through the content mapper.
typecheck: packages
    vp exec tsc -p tests --runExternalCode --pretty false

# Run the Rust tests, type-check the fixtures through the content mapper, and run them.
test: packages
    cargo test --workspace
    vp exec tsc -p tests --runExternalCode --pretty false
    vp test

# Regenerate the tree-sitter parser after changing editors/tree-sitter-effect/grammar.js.
grammar: install
    cd editors/tree-sitter-effect && ./node_modules/.bin/tree-sitter generate

# Check that the grammar parses every fixture and every example of the documentation without errors.
[script("bash", "-euo", "pipefail")]
grammar-test: install
    cd editors/tree-sitter-effect
    status=0
    for f in ../../tests/fixtures/*.effect ../../tests/type-errors/*.effect ../../tests/cli/*.effect; do
      if ./node_modules/.bin/tree-sitter parse "$f" | grep -qE "ERROR|MISSING"; then
        echo "parse errors in $f"; status=1
      fi
    done
    node test/examples.mts || status=1
    exit $status

# Build the VS Code extension package.
vscode: install
    cd editors/vscode && vp run build && vp exec vsce package --no-dependencies

# Build the Zed extension to check that it compiles.
zed:
    cargo build --manifest-path editors/zed/Cargo.toml --target wasm32-wasip2 --release

# Build the example library and import it as a consumer would; type-check, test and run the example program.
example: packages
    cd examples/library && vp run build && vp exec tsc -p tsconfig.check.json && node +check.ts
    cd examples/shop && vp exec tsc --runExternalCode --pretty false && vp test
    {{ effect_lang }} examples/shop/src/main.effect tea mug

# Format .effect files in place.
fmt: packages
    {{ effect_lang }} fmt tests examples
    cargo fmt --all

# Check formatting, lints and types.
check: packages
    {{ effect_lang }} fmt --check tests examples
    cargo fmt --all --check
    cargo clippy --workspace -- -D warnings
    cd packages/core && vp exec intent maintainer validate

# Pack the npm packages, install the tarballs into a copy of tests/consumer, and check each package there.
[script("bash", "-euo", "pipefail")]
pack-test: packages
    root=$PWD
    dir=$(mktemp -d "${TMPDIR:-/tmp}/effect-lang-consumer.XXXXXX")
    trap 'echo "the consumer project is in $dir"' ERR
    mkdir "$dir/packs"
    for p in core vite-plugin; do
      cp LICENSE "packages/$p/LICENSE"
      (cd "packages/$p" && bun pm pack --quiet --destination "$dir/packs" >/dev/null)
    done
    cp -R tests/consumer/. "$dir"
    pack() { echo "file:$(ls "$dir"/packs/effect-lang-"$1"-*.tgz)"; }
    jq -n \
      --arg core "$(pack core)" --arg plugin "$(pack vite-plugin)" \
      --argjson root "$(cat package.json)" \
      '{ name: "consumer", private: true, type: "module",
         dependencies: { effect: $root.devDependencies.effect },
         devDependencies: { "@effect-lang/core": $core,
           "@effect-lang/vite-plugin": $plugin, "@types/node": $root.devDependencies["@types/node"],
           typescript: $root.devDependencies.typescript, vite: "^8.0.0" },
         overrides: { "@effect-lang/core": $core } }' > "$dir/package.json"
    cd "$dir"
    bun install --silent
    expected=$'hello, Ann\nwho is Bob?'
    echo "type checking through the content mapper"
    node_modules/.bin/tsc -p . --runExternalCode
    echo "effect-lang under Node, with --check, and with node --import"
    test "$(node_modules/.bin/effect-lang src/main.effect Ann)" = "$expected"
    test "$(node_modules/.bin/effect-lang --check src/main.effect Ann)" = "$expected"
    test "$(node --import @effect-lang/core/register src/main.effect Ann)" = "$expected"
    echo "effect-lang under Bun"
    test "$(bun node_modules/@effect-lang/core/dist/bin/effect-lang.js src/main.effect Ann)" = "$expected"
    echo "effect-lang fmt and emit"
    node_modules/.bin/effect-lang fmt --check src
    node_modules/.bin/effect-lang emit src/greet.effect | grep -q 'consumer/src/greet/Names'
    node_modules/.bin/effect-lang emit src/greet.effect src/main.effect >/dev/null
    echo "the Vite plugin"
    node_modules/.bin/vite build --logLevel warn
    test "$(node dist/index.js)" = "hello, Ann"
    echo "the formatting server"
    message='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
    printf 'Content-Length: %d\r\n\r\n%s' "${#message}" "$message" \
      | node node_modules/@effect-lang/core/dist/bin/+format-server.js | grep -q documentFormattingProvider
    echo "the skill"
    test -f node_modules/@effect-lang/core/skills/effect-lang/SKILL.md
    cd "$root"
    rm -rf "$dir"
    echo "the packed packages work in a project of their own"

# Build everything, run every check, and publish the npm packages from this machine. Needs `npm login`.
[script("bash", "-euo", "pipefail")]
publish: check test grammar-test example pack-test
    if [ -n "$(git status --porcelain)" ]; then echo "commit the changes first"; exit 1; fi
    if [ "$(git branch --show-current)" != main ]; then echo "publish from main"; exit 1; fi
    git fetch --quiet origin main
    if [ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]; then echo "push main first"; exit 1; fi
    version=$(jq -r .version packages/core/package.json)
    for p in core vite-plugin; do
      if [ "$(jq -r .version "packages/$p/package.json")" != "$version" ]; then
        echo "packages/$p has another version than $version"; exit 1
      fi
    done
    if [ "$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')" != "$version" ]; then
      echo "the crates have another version than $version"; exit 1
    fi
    if curl -sf "https://registry.npmjs.org/@effect-lang%2fcore/$version" >/dev/null; then
      echo "$version is already published"; exit 1
    fi
    # The plugin depends on core, so core goes first.
    for p in core vite-plugin; do
      cp LICENSE "packages/$p/LICENSE"
      (cd "packages/$p" && bun publish --access public)
    done
    git tag "v$version"
    git push origin "v$version"
