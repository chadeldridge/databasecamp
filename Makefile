.DEFAULT_GOAL := help

PG_PORT ?= 5432
MYSQL_PORT ?= 3306
CONTAINER_RUNTIME ?=

ACTIONS := start stop status logs reset
ACTION := $(word 2,$(MAKECMDGOALS))

.PHONY: help pg mysql $(ACTIONS)

help:
	@printf '%s\n' \
		"Manage local test database containers." \
		"" \
		"Usage:" \
		"  make pg <action>       Manage the test PostgreSQL container" \
		"  make mysql <action>    Manage the test MySQL container" \
		"" \
		"Actions:" \
		"  start                  Create/start container, wait until ready, and seed sample data" \
		"  stop                   Stop running container" \
		"  status                 Show container state and connection details" \
		"  logs                   Print container logs" \
		"  reset                  Remove container (next start creates a fresh instance)" \
		"" \
		"Variables:" \
		"  PG_PORT=$(PG_PORT)" \
		"  MYSQL_PORT=$(MYSQL_PORT)" \
		"  CONTAINER_RUNTIME=$(CONTAINER_RUNTIME) (auto-detects podman or docker when empty)"

pg mysql:
	@PG_PORT="$(PG_PORT)" MYSQL_PORT="$(MYSQL_PORT)" CONTAINER_RUNTIME="$(CONTAINER_RUNTIME)" \
		./scripts/db-container.sh "$@" "$(ACTION)"

ifeq ($(filter pg mysql,$(firstword $(MAKECMDGOALS))),)
$(ACTIONS):
	@echo "Usage: make <pg|mysql> <start|stop|status|logs|reset>" >&2
	@exit 1
else
$(ACTIONS):
	@:
endif
