wac:
    cargo build -q --features python,jq --release --target wasm32-wasip2
    cd test-component && wkg wit fetch && cargo build -q --features python,jq --release --target wasm32-wasip2
    wac plug -o out.wasm --plug ./target/wasm32-wasip2/release/bash_wasm_component.wasm ./test-component/target/wasm32-wasip2/release/test_component.wasm
    wasmtime run --invoke 'run()' ./out.wasm

wac-no-python:
    cargo build -q --release --target wasm32-wasip2
    cd test-component && wkg wit fetch && cargo build -q --release --target wasm32-wasip2
    wac plug -o out.wasm --plug ./target/wasm32-wasip2/release/bash_wasm_component.wasm ./test-component/target/wasm32-wasip2/release/test_component.wasm
    wasmtime run --invoke 'run()' ./out.wasm

test:
    cd bash-agent && cargo test -q
    bun test

agent-build:
    cargo build -q --release --target wasm32-wasip2 --features python,jq
    cd bash-agent && wkg wit fetch && cargo build -q --release --target wasm32-wasip2
    wac plug -o agent.wasm --plug ./target/wasm32-wasip2/release/bash_wasm_component.wasm ./bash-agent/target/wasm32-wasip2/release/bash_agent.wasm

# usage: [BASH_AGENT_DEBUG=1] [LLM_PROVIDER=anthropic|openai] [OPENAI_API_KEY=...|ANTHROPIC_API_KEY=...] just agent <zip-url> "<prompt>"
agent zip_url prompt: agent-build
    wasmtime run -S http --env LLM_PROVIDER --env BASH_AGENT_DEBUG --env ANTHROPIC_API_KEY --env ANTHROPIC_MODEL --env ANTHROPIC_BASE_URL --env OPENAI_API_KEY --env OPENAI_MODEL --env OPENAI_BASE_URL --invoke 'run("{{zip_url}}", "{{prompt}}")' ./agent.wasm
