# syntax=docker/dockerfile:1
# Static SPA image: Vite build served by nginx (SPA fallback to index.html).
#   docker build -f infra/docker/web.Dockerfile --build-arg VITE_API_URL=http://127.0.0.1:18080 -t clearspeak/web .
FROM node:22-bookworm-slim AS build
RUN corepack enable
WORKDIR /app/web/app
COPY web/app/package.json web/app/pnpm-lock.yaml web/app/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/design/ /app/web/design/
# The legal pages import docs/legal/*.md at build time.
COPY docs/legal/ /app/docs/legal/
COPY web/app/ ./
ARG VITE_API_URL=http://127.0.0.1:8080
ENV VITE_API_URL=$VITE_API_URL
RUN pnpm build

FROM nginx:1.27-alpine AS runtime
COPY infra/docker/web-nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /app/web/app/dist /usr/share/nginx/html
EXPOSE 80
