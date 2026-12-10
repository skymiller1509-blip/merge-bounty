.PHONY: demo deploy test lint wasm action-test web

demo:
	./scripts/demo.sh

deploy:
	./scripts/deploy.sh

test:
	cargo test
	cd action && npm ci && npm test

lint:
	cargo fmt --all -- --check
	cargo clippy --all-targets -- -D warnings
	cd action && npm run typecheck

wasm:
	stellar contract build

web:
	cd web && npm install && npm run dev
