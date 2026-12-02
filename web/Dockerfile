# Pinned to a specific patched Node 22 LTS ("Jod") on Alpine 3.24, by digest, so
# builds are reproducible and immune to tag re-pushes. Bump the version + digest to
# pick up base-image security patches (docker pull node:22-alpine && docker inspect).
FROM node:22.23.5-alpine3.24@sha256:1314fb30ec37592d5845e5a160d522c0e680972aa534549940b8d73bde88481a AS base

FROM base AS deps
RUN apk add --no-cache libc6-compat
WORKDIR /app
COPY package.json yarn.lock* package-lock.json* pnpm-lock.yaml* ./
RUN \
  if [ -f yarn.lock ]; then yarn --frozen-lockfile; \
  elif [ -f package-lock.json ]; then npm ci; \
  elif [ -f pnpm-lock.yaml ]; then corepack enable pnpm && pnpm i --frozen-lockfile; \
  else echo "Lockfile not found." && exit 1; \
  fi

FROM base AS builder
WORKDIR /app
COPY --from=deps /app/node_modules ./node_modules
COPY . .

ARG NEXT_PUBLIC_API_HOST
ARG NEXT_PUBLIC_API_IMAGE_HOST
ARG NEXT_PUBLIC_AUTH_BYPASS=false

ENV NEXT_TELEMETRY_DISABLED=1
ENV NEXT_PUBLIC_API_HOST=$NEXT_PUBLIC_API_HOST
ENV NEXT_PUBLIC_API_IMAGE_HOST=$NEXT_PUBLIC_API_IMAGE_HOST
ENV NEXT_PUBLIC_AUTH_BYPASS=$NEXT_PUBLIC_AUTH_BYPASS

RUN \
  if [ -f yarn.lock ]; then yarn run build; \
  elif [ -f package-lock.json ]; then npm run build; \
  elif [ -f pnpm-lock.yaml ]; then corepack enable pnpm && pnpm run build; \
  else echo "Lockfile not found." && exit 1; \
  fi
RUN mkdir -p public

FROM base AS runner
WORKDIR /app

ENV NODE_ENV=production

# The standalone server only needs `node`. Drop the base image's npm, npx, corepack and yarn so
# their bundled dependencies (e.g. cross-spawn) don't ship or show up in CVE scans. apk upgrade
# picks up Alpine security fixes published after the pinned base digest.
RUN apk upgrade --no-cache && rm -rf /usr/local/lib/node_modules /opt/yarn-* \
      /usr/local/bin/npm /usr/local/bin/npx /usr/local/bin/corepack /usr/local/bin/yarn /usr/local/bin/yarnpkg

RUN addgroup --system --gid 1001 nodejs
RUN adduser --system --uid 1001 nextjs

COPY --from=builder /app/public ./public

RUN mkdir .next
RUN chown nextjs:nodejs .next

COPY --from=builder --chown=nextjs:nodejs /app/.next/standalone ./
COPY --from=builder --chown=nextjs:nodejs /app/.next/static ./.next/static

USER nextjs

EXPOSE 3000

ENV PORT=3000

CMD HOSTNAME="0.0.0.0" node server.js
