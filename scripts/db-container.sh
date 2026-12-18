#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

usage() {
    cat >&2 <<'EOF'
Usage: db-container.sh <pg|mysql> <start|stop|status|logs|reset>
EOF
    exit 1
}

detect_runtime() {
    if [[ -n "${CONTAINER_RUNTIME:-}" ]]; then
        if ! command -v "$CONTAINER_RUNTIME" >/dev/null 2>&1; then
            echo "error: CONTAINER_RUNTIME '$CONTAINER_RUNTIME' not found in PATH" >&2
            exit 1
        fi
        printf '%s\n' "$CONTAINER_RUNTIME"
        return
    fi

    if command -v podman >/dev/null 2>&1; then
        printf 'podman\n'
    elif command -v docker >/dev/null 2>&1; then
        printf 'docker\n'
    else
        echo "error: neither podman nor docker found in PATH" >&2
        exit 1
    fi
}

container_exists() {
    "$RUNTIME" inspect "$CONTAINER" >/dev/null 2>&1
}

container_running() {
    local running
    running="$("$RUNTIME" inspect --format '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)"
    [[ "$running" == "true" ]]
}

check_ready() {
    case "$ENGINE" in
        pg)
            "$RUNTIME" exec "$CONTAINER" pg_isready -U "$DB_USER" -d "$DB_NAME" >/dev/null 2>&1 &&
                "$RUNTIME" exec "$CONTAINER" psql -U "$DB_USER" -d "$DB_NAME" -tAc "SELECT 1" >/dev/null 2>&1
            ;;
        mysql)
            "$RUNTIME" exec "$CONTAINER" mysqladmin ping -h 127.0.0.1 -u "$DB_USER" --silent >/dev/null 2>&1 &&
                "$RUNTIME" exec "$CONTAINER" mysql -h 127.0.0.1 -u "$DB_USER" "$DB_NAME" -NBe "SELECT 1" >/dev/null 2>&1
            ;;
    esac
}

wait_for_ready() {
    local max_wait elapsed
    elapsed=0
    if [[ "$ENGINE" == "pg" ]]; then
        max_wait=60
    else
        max_wait=90
    fi

    printf 'Waiting for %s (%s) to become ready' "$CONTAINER" "$ENGINE"
    while ((elapsed < max_wait)); do
        if ! container_running; then
            printf '\n' >&2
            echo "error: container '$CONTAINER' stopped unexpectedly; recent logs:" >&2
            "$RUNTIME" logs --tail 40 "$CONTAINER" >&2 || true
            exit 1
        fi
        if check_ready; then
            printf ' ready.\n'
            return 0
        fi
        printf '.'
        sleep 1
        elapsed=$((elapsed + 1))
    done

    printf '\n' >&2
    echo "error: timed out after ${max_wait}s waiting for '$CONTAINER'; recent logs:" >&2
    "$RUNTIME" logs --tail 40 "$CONTAINER" >&2 || true
    exit 1
}

seed_database() {
    if [[ ! -f "$SEED_FILE" ]]; then
        return 0
    fi
    echo "Seeding $ENGINE database '$DB_NAME' from ${SEED_FILE##*/}..."
    case "$ENGINE" in
        pg)
            "$RUNTIME" exec -i "$CONTAINER" \
                psql -v ON_ERROR_STOP=1 -U "$DB_USER" -d "$DB_NAME" >/dev/null < "$SEED_FILE"
            ;;
        mysql)
            "$RUNTIME" exec -i "$CONTAINER" \
                mysql -h 127.0.0.1 -u "$DB_USER" "$DB_NAME" < "$SEED_FILE"
            ;;
    esac
}

print_connection_info() {
    echo "Connection: host=127.0.0.1 port=$HOST_PORT database=$DB_NAME user=$DB_USER (no password)"
}

cmd_start() {
    if container_running; then
        echo "Container '$CONTAINER' is already running."
    elif container_exists; then
        echo "Starting existing container '$CONTAINER'..."
        "$RUNTIME" start "$CONTAINER" >/dev/null
    else
        echo "Creating and starting container '$CONTAINER' ($IMAGE) on 127.0.0.1:${HOST_PORT}..."
        case "$ENGINE" in
            pg)
                "$RUNTIME" run -d \
                    --name "$CONTAINER" \
                    -p "127.0.0.1:${HOST_PORT}:${CONTAINER_PORT}" \
                    -e POSTGRES_HOST_AUTH_METHOD=trust \
                    -e "POSTGRES_USER=${DB_USER}" \
                    -e "POSTGRES_DB=${DB_NAME}" \
                    "$IMAGE" >/dev/null
                ;;
            mysql)
                "$RUNTIME" run -d \
                    --name "$CONTAINER" \
                    -p "127.0.0.1:${HOST_PORT}:${CONTAINER_PORT}" \
                    -e MYSQL_ALLOW_EMPTY_PASSWORD=yes \
                    -e "MYSQL_DATABASE=${DB_NAME}" \
                    "$IMAGE" >/dev/null
                ;;
        esac
    fi

    wait_for_ready
    seed_database
    print_connection_info
}

cmd_stop() {
    if container_running; then
        echo "Stopping container '$CONTAINER'..."
        "$RUNTIME" stop "$CONTAINER" >/dev/null
        echo "Container '$CONTAINER' stopped."
    elif container_exists; then
        echo "Container '$CONTAINER' is already stopped."
    else
        echo "Container '$CONTAINER' does not exist."
    fi
}

cmd_status() {
    local state
    if container_running; then
        state="running"
    elif container_exists; then
        state="stopped"
    else
        state="not created"
    fi
    echo "$CONTAINER ($ENGINE): $state"
    print_connection_info
}

cmd_logs() {
    if ! container_exists; then
        echo "error: container '$CONTAINER' does not exist" >&2
        exit 1
    fi
    "$RUNTIME" logs "$CONTAINER"
}

cmd_reset() {
    if container_exists; then
        echo "Removing container '$CONTAINER'..."
        "$RUNTIME" rm -f "$CONTAINER" >/dev/null
        echo "Container '$CONTAINER' removed."
    else
        echo "Container '$CONTAINER' does not exist."
    fi
}

if (($# < 2)) || [[ -z "${1:-}" ]] || [[ -z "${2:-}" ]]; then
    usage
fi

ENGINE="$1"
ACTION="$2"
RUNTIME="$(detect_runtime)"

case "$ENGINE" in
    pg)
        CONTAINER="dbc-test-postgres"
        IMAGE="${PG_IMAGE:-docker.io/library/postgres:16-alpine}"
        HOST_PORT="${PG_PORT:-5432}"
        CONTAINER_PORT=5432
        DB_USER="postgres"
        DB_NAME="dbc_test"
        SEED_FILE="$SCRIPT_DIR/seed-pg.sql"
        ;;
    mysql)
        CONTAINER="dbc-test-mysql"
        IMAGE="${MYSQL_IMAGE:-docker.io/library/mysql:8.4}"
        HOST_PORT="${MYSQL_PORT:-3306}"
        CONTAINER_PORT=3306
        DB_USER="root"
        DB_NAME="dbc_test"
        SEED_FILE="$SCRIPT_DIR/seed-mysql.sql"
        ;;
    *)
        usage
        ;;
esac

case "$ACTION" in
    start)
        cmd_start
        ;;
    stop)
        cmd_stop
        ;;
    status)
        cmd_status
        ;;
    logs)
        cmd_logs
        ;;
    reset)
        cmd_reset
        ;;
    *)
        usage
        ;;
esac
