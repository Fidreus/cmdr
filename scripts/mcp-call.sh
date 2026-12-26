#!/bin/bash
set -euo pipefail

# Call a tool on Cmdr's MCP server (JSON-RPC over HTTP).
#
# This is the CLI fallback for when the wired-up MCP tools (mcp__cmdr-dev__*) aren't
# connected in an agent session: it talks to the same server, connects independently,
# and discovers the port + bearer token from the running instance's data dir itself.
#
# With --socket (first argument) it goes through the agent socket instead, the way a real agent does: it runs
# `target/debug/cmdr-cli mcp` (building it when missing) against the same data dir, so Cmdr sees a socket caller
# with its own identity and standing, not the debug HTTP door's. Works in any build that has the agent switch on.
#
# Usage:
#   ./scripts/mcp-call.sh [--socket] <tool_name> [json_args]
#   ./scripts/mcp-call.sh [--socket] --list-tools
#   ./scripts/mcp-call.sh [--socket] --read-resource <uri>
#   ./scripts/mcp-call.sh --raw <json-rpc-body>   (HTTP only)
#   ./scripts/mcp-call.sh --help
#
# Examples:
#   ./scripts/mcp-call.sh search '{"pattern":"*.pdf","limit":5}'
#   ./scripts/mcp-call.sh ai_search '{"query":"recent invoices"}'
#   ./scripts/mcp-call.sh nav_to_path '{"pane":"left","path":"/Users"}'
#   ./scripts/mcp-call.sh --list-tools
#   ./scripts/mcp-call.sh --read-resource 'cmdr://state'

# Port discovery precedence (P2/P3 ephemeral-port design):
#   1. CMDR_MCP_PORT env: explicit pin wins.
#   2. Read <data_dir>/mcp.port (the server writes it atomically after bind). The data
#      dir comes from CMDR_DATA_DIR, else is derived from CMDR_INSTANCE_ID (per OS,
#      mirroring tauri-wrapper.ts + instance-id.ts), else defaults to the "dev"
#      instance so a bare `./scripts/mcp-call.sh` against a stock `pnpm dev` works.
#   3. Fail loud. No legacy hardcoded-port fallback: the dev default is an EPHEMERAL
#      port (developer.mcpPort = 0), so a missing port file means the server hasn't
#      bound yet (or crashed) — we want a clear error, not a connection to whatever
#      happens to be listening on an old default.
HOST="127.0.0.1"
# The client has to outlast the server's own longest wait, so a call ends with
# Cmdr's typed answer instead of a curl timeout: a tool that a person confirms
# first holds its reply for up to five minutes (`ASK_EXPIRY` in
# `crates/cmdr-tools/src/ask.rs`), and a search up to its `maxWaitSeconds` (120 max).
TIMEOUT="${CMDR_MCP_TIMEOUT:-310}"

resolve_data_dir() {
    # Mirrors computeAppDataDir() in apps/desktop/scripts/instance-id.ts.
    local instance="$1"
    local identifier="com.veszelovszki.cmdr-${instance}"
    case "$(uname -s)" in
        Darwin)
            echo "${HOME}/Library/Application Support/${identifier}"
            ;;
        *)
            echo "${XDG_DATA_HOME:-${HOME}/.local/share}/${identifier}"
            ;;
    esac
}

read_port_file() {
    local data_dir="$1"
    local port_file="${data_dir}/mcp.port"
    if [[ ! -f "$port_file" ]]; then
        echo "Error: port file not found at ${port_file}." >&2
        echo "Is Cmdr running (pnpm dev) and the MCP server enabled? The server writes the file after it binds." >&2
        echo "For a worktree session, set CMDR_INSTANCE_ID=dev-<slug>; to skip discovery, pin CMDR_MCP_PORT." >&2
        exit 1
    fi
    # File format: ASCII decimal port + newline (see port_file.rs).
    local raw
    raw="$(<"$port_file")"
    raw="${raw//[[:space:]]/}"
    if [[ ! "$raw" =~ ^[0-9]+$ ]]; then
        echo "Error: port file ${port_file} content not a valid u16: ${raw}" >&2
        exit 1
    fi
    echo "$raw"
}

# Read the per-instance bearer token the server writes (0o600) next to mcp.port. Required:
# every /mcp request must carry `Authorization: Bearer <token>` (see mcp/server.rs). A
# missing token file means the server hasn't written it yet (or crashed) — fail loudly
# rather than send an unauthenticated request that the server will reject.
read_token_file() {
    local data_dir="$1"
    local token_file="${data_dir}/mcp.token"
    if [[ ! -f "$token_file" ]]; then
        echo "Error: MCP token file not found at ${token_file}. Is Cmdr running and the MCP server enabled?" >&2
        exit 1
    fi
    local raw
    raw="$(<"$token_file")"
    raw="${raw//[[:space:]]/}"
    if [[ -z "$raw" ]]; then
        echo "Error: MCP token file ${token_file} is empty." >&2
        exit 1
    fi
    echo "$raw"
}

SOCKET_MODE=0
if [[ "${1:-}" == "--socket" ]]; then
    SOCKET_MODE=1
    shift
fi

# Print help without needing a running server (no port/token resolution).
case "${1:-}" in
    -h|--help|"")
        echo "Call a tool on Cmdr's MCP server (JSON-RPC over HTTP)."
        echo ""
        echo "This is the CLI fallback when the wired-up MCP tools (mcp__cmdr-dev__* /"
        echo "mcp__tauri__*) aren't connected in your session: it talks to the same server"
        echo "and discovers the port + bearer token from the running instance by itself."
        echo ""
        echo "Usage:"
        echo "  ./scripts/mcp-call.sh [--socket] <tool_name> [json_args]"
        echo "      --socket  go through the agent socket via cmdr-cli, as a real agent would (no port or token)"
        echo "  ./scripts/mcp-call.sh --list-tools             List every tool + its parameter schema"
        echo "  ./scripts/mcp-call.sh --read-resource <uri>    Read a resource (cmdr://state, cmdr://logs, ...)"
        echo "  ./scripts/mcp-call.sh --raw <json-rpc-body>    Send a raw JSON-RPC request"
        echo ""
        echo "Environment (all optional; a stock 'pnpm dev' session needs none of these):"
        echo "  CMDR_MCP_PORT     Pin a specific port; wins over the port file."
        echo "  CMDR_MCP_TOKEN    Pin the bearer token; wins over <data_dir>/mcp.token."
        echo "  CMDR_INSTANCE_ID  Which instance's <data_dir> to discover from (default: dev)."
        echo "                    Worktree sessions ('pnpm dev --worktree foo') use dev-foo."
        echo "  CMDR_DATA_DIR     Overrides the data-dir derivation entirely."
        echo "  CMDR_MCP_TIMEOUT  Seconds to wait for a reply (default 310: a person-confirmed tool can hold one for 300)."
        echo ""
        echo "Examples:"
        echo "  ./scripts/mcp-call.sh search '{\"pattern\":\"*.pdf\",\"limit\":5}'"
        echo "  ./scripts/mcp-call.sh ai_search '{\"query\":\"recent invoices\"}'"
        echo "  ./scripts/mcp-call.sh nav_to_path '{\"pane\":\"left\",\"path\":\"/Users\"}'"
        echo "  ./scripts/mcp-call.sh --list-tools"
        echo "  ./scripts/mcp-call.sh --read-resource 'cmdr://state'"
        exit 0
        ;;
esac

# Resolve the data dir (when discoverable) so we can read both the port file and the token
# file. Precedence mirrors the port logic: an explicit CMDR_DATA_DIR or CMDR_INSTANCE_ID
# pins the dir; a bare CMDR_MCP_PORT pin or the bare default both fall back to the dev
# instance ("dev") so a stock `pnpm dev` session works out of the box.
if [[ -n "${CMDR_DATA_DIR:-}" ]]; then
    DATA_DIR="$CMDR_DATA_DIR"
elif [[ -n "${CMDR_INSTANCE_ID:-}" ]]; then
    DATA_DIR="$(resolve_data_dir "$CMDR_INSTANCE_ID")"
else
    DATA_DIR="$(resolve_data_dir "dev")"
fi

# --socket: speak MCP over stdio to `cmdr-cli mcp`, which forwards to the instance's agent socket. The socket's
# address comes from the data dir, which `cmdr-cli` reads from CMDR_DATA_DIR, so export what we resolved. The
# writer half of the pipeline keeps stdin open until the reply with our id shows up in the output file, then
# closes it so `cmdr-cli` ends (bash 3.2 has no coproc).
socket_call() {
    local method="$1" params="$2" cli out root
    root="$(cd "$(dirname "$0")/.." && pwd)"
    cli="${root}/target/debug/cmdr-cli"
    if [[ ! -x "$cli" ]]; then
        echo "Building cmdr-cli (target/debug/cmdr-cli is missing)..." >&2
        (cd "$root" && cargo build -p cmdr-cli >&2) || exit 1
    fi
    out="$(mktemp)"
    local init='{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"mcp-call","version":"1.0"}}}'
    local initialized='{"jsonrpc":"2.0","method":"notifications/initialized"}'
    local call="{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"${method}\",\"params\":${params}}"
    {
        printf '%s\n' "$init" "$initialized" "$call"
        local waited=0
        while ! grep -q '"id":1[,}]' "$out" 2>/dev/null; do
            sleep 0.1
            waited=$((waited + 1))
            if [[ $waited -gt $((TIMEOUT * 10)) ]]; then break; fi
        done
    } | CMDR_DATA_DIR="$DATA_DIR" "$cli" mcp >"$out"
    local reply
    reply="$(grep '"id":1[,}]' "$out" | head -1)"
    rm -f "$out"
    if [[ -z "$reply" ]]; then
        echo "Error: no reply over the agent socket in ${DATA_DIR}. Is the app running with the agent switch on?" >&2
        exit 1
    fi
    if command -v jq &>/dev/null; then echo "$reply" | jq .; else echo "$reply"; fi
}

if [[ $SOCKET_MODE -eq 1 ]]; then
    case "${1:-}" in
        --list-tools) socket_call "tools/list" "{}" ;;
        --read-resource) socket_call "resources/read" "{\"uri\":\"${2:?Missing resource URI}\"}" ;;
        --raw) echo "Error: --raw is HTTP only." >&2; exit 1 ;;
        *)
            args="${2:-}"
            [ -n "$args" ] || args='{}'
            socket_call "tools/call" "{\"name\":\"${1}\",\"arguments\":${args}}"
            ;;
    esac
    exit 0
fi

# Port: an explicit pin wins; otherwise read the port file the server wrote. No
# hardcoded fallback — the dev default is an ephemeral port, so a fixed number
# would connect to the wrong thing or nothing (see the precedence note above).
if [[ -n "${CMDR_MCP_PORT:-}" ]]; then
    PORT="$CMDR_MCP_PORT"
else
    PORT="$(read_port_file "$DATA_DIR")"
fi

# The token is mandatory. CMDR_MCP_TOKEN env wins (handy when you pinned a port/dir);
# otherwise read <data_dir>/mcp.token.
if [[ -n "${CMDR_MCP_TOKEN:-}" ]]; then
    TOKEN="$CMDR_MCP_TOKEN"
else
    TOKEN="$(read_token_file "$DATA_DIR")"
fi

BASE_URL="http://${HOST}:${PORT}/mcp"

# Track JSON-RPC request ID
ID=1

# Send one JSON-RPC body. Prints the response on stdout and, when the call didn't
# land, an explanation on stderr naming WHICH way it failed. Returns curl's exit
# code, or 22 for an HTTP error status.
#
# ❌ Don't collapse this back to `curl -sf … 2>/dev/null`: it turned every failure
# (nothing listening, a stale port file, an HTTP 403, a wrong instance) into the
# same "not reachable" line, which is a dead end for whoever is debugging.
rpc() {
    local body="$1" response status curl_status
    response=$(curl -s --max-time "$TIMEOUT" -w '\n%{http_code}' -X POST "$BASE_URL" \
        -H 'Content-Type: application/json' \
        -H "Authorization: Bearer ${TOKEN}" \
        -d "$body")
    curl_status=$?
    if [[ $curl_status -ne 0 ]]; then
        explain_unreachable "$curl_status"
        return "$curl_status"
    fi
    status="${response##*$'\n'}"
    response="${response%$'\n'*}"
    if [[ "$status" != 2* ]]; then
        echo "Error: the MCP server answered HTTP ${status} at ${BASE_URL}." >&2
        echo "  Response: ${response}" >&2
        echo "  A 403 usually means the token in ${DATA_DIR}/mcp.token is from an older run; restart Cmdr or re-read it." >&2
        return 22
    fi
    printf '%s' "$response"
}

# Say what a failed connection most likely means. Connection-refused is the one
# that has actually bitten: a worktree instance restarts on every Rust edit, so a
# port file left behind by a dead run points at nothing.
explain_unreachable() {
    local curl_status="$1"
    echo "Error: couldn't reach the MCP server at ${BASE_URL} (curl exit ${curl_status})." >&2
    echo "  Instance data dir: ${DATA_DIR}" >&2
    if [[ $curl_status -eq 7 ]]; then
        echo "  Nothing is listening on port ${PORT}. Either Cmdr isn't running for this instance, or the port" >&2
        echo "  file is stale: the server takes a fresh ephemeral port every launch, and 'pnpm dev' relaunches" >&2
        echo "  the app on every Rust edit. Check with:" >&2
        echo "    pgrep -fl Cmdr    and    cat '${DATA_DIR}/mcp.port'" >&2
        echo "  For a worktree session, start it with: pnpm dev --worktree <slug>" >&2
    elif [[ $curl_status -eq 28 ]]; then
        echo "  The request timed out after ${TIMEOUT}s, and giving up took down whatever the call was waiting on." >&2
        echo "  A tool whose description says a person confirms first waits up to five minutes for their answer" >&2
        echo "  in Cmdr's window; a dev app launched with CMDR_MCP_DIRECT_MODE=1 skips that question. A search that" >&2
        echo "  walks an unindexed drive can take long too. Raise the wait with CMDR_MCP_TIMEOUT, or pass a smaller" >&2
        echo "  maxWaitSeconds." >&2
    fi
}

rpc_pretty() {
    local result
    result=$(rpc "$1") || exit 1

    if command -v jq &>/dev/null; then
        echo "$result" | jq .
    else
        echo "$result"
    fi
}

# Initialize session (required before tools/call)
init() {
    local body
    body=$(cat <<'JSON'
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"mcp-call","version":"1.0"}}}
JSON
    )
    rpc "$body" >/dev/null || exit 1
}

case "${1:-}" in
    --list-tools)
        init
        rpc_pretty '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'
        ;;
    --read-resource)
        uri="${2:?Missing resource URI}"
        init
        rpc_pretty "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"resources/read\",\"params\":{\"uri\":\"${uri}\"}}"
        ;;
    --raw)
        body="${2:?Missing JSON-RPC body}"
        rpc_pretty "$body"
        ;;
    *)
        tool_name="$1"
        # A tool called with no arguments sends an empty object. `${2:-\{\}}` kept the
        # backslash inside double quotes and sent `\{}`, which the server rejects.
        args="${2:-}"
        [ -n "$args" ] || args='{}'
        init
        # Build JSON-RPC request
        body="{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"${tool_name}\",\"arguments\":${args}}}"
        rpc_pretty "$body"
        ;;
esac
