// The dashboard is a Worker with static assets, built by `@sveltejs/adapter-cloudflare`.
// `pnpm build` reads this file and writes the Worker, its assets, and the deploy config to
// `.cloudflare/output/v1/`, which `cf deploy --prebuilt` ships.
// No `entrypoint` or assets directory here: the adapter sets both.
// Secrets (`cf workers secrets update`) and the runbook: `DETAILS.md` § Deployment and env vars.
import { bindings, defineConfig } from 'cf/config'

export default defineConfig({
  worker: {
    name: 'cmdr-analytics-dashboard',
    compatibilityDate: '2026-11-18',
    // The sources fetch `api.getcmdr.com`, another Worker's route on this same zone. Without this flag,
    // such a subrequest skips that route and goes to the record's origin, answering 522 (verified on
    // the first deploy, 2026-12-02); with it, `fetch` routes as if from the public internet.
    compatibilityFlags: ['global_fetch_strictly_public'],

    // The only way in is the Access-protected custom domain. No `*.workers.dev` alias and no preview
    // URLs, since neither passes through Access (the in-app JWT gate in `hooks.server.ts` stays as
    // defense in depth).
    workersDev: false,
    previewUrls: false,
    domains: ['analdash.getcmdr.com'],

    // `console.error` in `handleError` and the sources lands here.
    observability: { enabled: true },

    // Non-secret config, public already (the website IDs ship in each site's tracking snippet). The
    // secrets live on the Worker: UMAMI_PASSWORD, PADDLE_API_KEY_LIVE, POSTHOG_API_KEY,
    // LICENSE_SERVER_ADMIN_TOKEN, and GITHUB_TOKEN. Declared in `src/env.ts`.
    env: {
      ASSETS: bindings.assets(),
      UMAMI_API_URL: bindings.text('https://anal.veszelovszki.com'),
      UMAMI_USERNAME: bindings.text('admin'),
      UMAMI_WEBSITE_ID: bindings.text('5ea041ae-b99d-4c31-b031-89c4a0005456'),
      UMAMI_BLOG_WEBSITE_ID: bindings.text('3ee5c901-70bf-4dc4-bd79-bca403db6aca'),
      UMAMI_PRVW_WEBSITE_ID: bindings.text('a963eeab-7c38-49cb-a968-83a3c82b31d1'),
      POSTHOG_PROJECT_ID: bindings.text('136072'),
      POSTHOG_API_URL: bindings.text('https://eu.posthog.com'),
    },
  },
})
