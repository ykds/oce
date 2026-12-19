#!/bin/bash
set -eu
# The offline node must fail at connect time, without an HTTP proxy returning 502.
export NO_PROXY="${NO_PROXY:-},127.0.0.1" no_proxy="${no_proxy:-},127.0.0.1"
ids=()
cleanup(){ if (( ${#ids[@]} == 0 )); then return; fi; for id in "${ids[@]}"; do docker stop -t 2 "$id" >/dev/null; done; }
trap cleanup EXIT
start_db(){
 local key=$1 port=$2 id
 shift 2
 id=$(docker run --rm -d -p "127.0.0.1::$port" "$@")
 ids+=("$id")
 export "$key=$(docker port "$id" "$port/tcp" | cut -d: -f2)"
}
export OCE_FIXTURE_TOKEN="$(openssl rand -hex 16)"
export POSTGRES_PASSWORD="$OCE_FIXTURE_TOKEN" CLICKHOUSE_PASSWORD="$OCE_FIXTURE_TOKEN" MONGO_INITDB_ROOT_PASSWORD="$OCE_FIXTURE_TOKEN"
start_db PG 5432 -e POSTGRES_PASSWORD postgres:16-alpine
start_db CH 8123 -e CLICKHOUSE_PASSWORD clickhouse/clickhouse-server:24-alpine
start_db MG 27017 -e MONGO_INITDB_ROOT_USERNAME=demo -e MONGO_INITDB_ROOT_PASSWORD mongo:7
start_db TD1 6041 tdengine/tdengine:3.0.5.0
start_db TD2 6041 tdengine/tsdb:3.4.2.2
sleep 10
cargo test --offline live -- --ignored --nocapture
