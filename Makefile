DATABASE_URL      ?= postgres://symo:symo@127.0.0.1:55433/symoai
TEST_DATABASE_URL ?= postgres://symo:symo@127.0.0.1:55433/symoai_test

.PHONY: run stop db backend frontend-dev build test test-backend test-frontend lint-playbooks target

run:               ## DB + backend + frontend dev server (see run.sh --help)
	./run.sh

stop:              ## stop everything started by run.sh
	./run.sh stop

db:                ## start PostgreSQL (docker-compose.yml)
	podman-compose up -d || docker compose up -d

backend:           ## run the API server on :8080 (serves frontend/dist too)
	cd backend && DATABASE_URL=$(DATABASE_URL) cargo run

frontend-dev:      ## Vite dev server on :5173, proxies /api to :8080
	cd frontend && npm run dev

build:             ## release build of backend + frontend (see build.sh --help)
	./build.sh

test: test-backend test-frontend lint-playbooks

test-backend:      ## unit tests, playbook tests (localhost) and API tests (if TEST_DATABASE_URL reachable)
	cd backend && TEST_DATABASE_URL=$(TEST_DATABASE_URL) cargo test

test-frontend:
	cd frontend && npm test

lint-playbooks:
	cd ansible && for p in playbooks/*.yml; do ansible-playbook --syntax-check -i localhost, $$p || exit 1; done

target:            ## disposable Debian SSH target on 127.0.0.1:2222 (user/pass symo/symo)
	podman build -t localhost/symoai-testtarget testenv
	podman run -d --name symoai-target -p 127.0.0.1:2222:22 localhost/symoai-testtarget
