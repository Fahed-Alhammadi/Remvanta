# The browsers for scripts/e2e-tunnel.sh: Playwright's image with its Firefox, and Chrome as people
# have it. With a sound server, as Firefox plays nothing without one. Not shipped. PLAYWRIGHT is the version in apps/console/package.json.
ARG PLAYWRIGHT
FROM mcr.microsoft.com/playwright:v${PLAYWRIGHT}-noble
ARG PLAYWRIGHT
RUN apt-get update && apt-get install -y --no-install-recommends pulseaudio && rm -rf /var/lib/apt/lists/*
WORKDIR /work
RUN npm init -y >/dev/null && npm install --no-audit --no-fund "@playwright/test@${PLAYWRIGHT}" && npx playwright install chrome
