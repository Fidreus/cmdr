# Deploying Remark42

Remark42 provides blog comments at `comments.getcmdr.com`. It runs as a Docker container alongside the website.

## Prerequisites

- Docker and Docker Compose on the server
- The `proxy-net` Docker network (created during website deployment)
- Caddy (or another reverse proxy) for TLS termination
- OAuth credentials for at least one provider (GitHub, Google)

## Configuration

### 1. Set environment variables

On the server, create or update `.env` in `apps/website/`:

```
REMARK42_SECRET=<random-secret-for-signing>
AUTH_GITHUB_CID=<github-oauth-app-client-id>
AUTH_GITHUB_CSEC=<github-oauth-app-client-secret>
AUTH_GOOGLE_CID=<google-oauth-client-id>
AUTH_GOOGLE_CSEC=<google-oauth-client-secret>
```

Generate the secret with `openssl rand -hex 32`.

### 2. Start the container

```bash
cd /opt/cmdr/apps/website
docker compose up -d remark42
```

### 3. Add Caddy route

In your Caddyfile, add:

The live route is in the infra repo's `hetzner/services/caddy/Caddyfile`. It must replace both client-address headers
with the connection's own address, because `TRUSTED_PROXY` makes Remark42 believe them:

```
comments.getcmdr.com {
    reverse_proxy remark42:8080 {
        header_up X-Forwarded-For {remote_host}
        header_up X-Real-IP {remote_host}
    }
}
```

`{remote_host}` is right only because this host is not behind Cloudflare. Caddy appends to a visitor's `X-Forwarded-For`
and passes their `X-Real-IP` through untouched, and v1.19.0+ takes `X-Real-IP` from a trusted proxy as sent, so without
both lines a visitor picks their own address (rate limits, vote dedup). Then restart Caddy:
`docker compose restart caddy` (from the Caddy directory).

## Settings that need a decision

- **`PREMODERATION=none`**: David wants comments with links to appear at once. v1.19.0's default, `links`, holds them
  until an admin approves.
- **`ADMIN_SHARED_ID`**: v1.19.0+ makes a GitHub user's id from their numeric account id (`github_` + sha1 of
  `gid:<id>`), but a user with comments under the older login-based id (`github_` + sha1 of the login) keeps that one at
  sign-in. David has comments here, so he signs in under the login-based id; the compose file lists both, plus his
  Google id.

## Verification

```bash
# Check the container is running
docker ps | grep remark42

# Test the endpoint
curl -s https://comments.getcmdr.com/ping
# Should return "pong"

# Premoderation off and the admins as configured
curl -s 'https://comments.getcmdr.com/api/v1/config?site=getcmdr' | jq '{version, premoderation, admins}'
```

The client hash in `docker logs remark42` (the 12-hex field) must be the same for a request with a forged `X-Real-IP` as
without one (verified on v1.19.0, 2026-12-17). Sign-in breaks only in the OAuth round trip, so check that
`/auth/github/login` and `/auth/google/login` redirect to the provider after an upgrade.

## Data

Remark42 data is stored in the `remark42-data` Docker volume at `/srv/var` inside the container. Back up this volume
regularly.
