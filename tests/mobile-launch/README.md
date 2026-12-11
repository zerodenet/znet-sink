# Mobile cold-launch browser fixture

```sh
pnpm test:ui-browser --config tests/mobile-launch/playwright.config.ts
```

The suite starts the real SvelteKit `/` entry on port 4258 with a mock Tauri
bridge. It exercises pre-paint theming, readiness and the visual deadline,
failure/retry, reduced motion, and handoff without reopening the first-use
guide or replaying on resume. It does not test the Android system splash,
installed WebViews, or VPN connectivity.
