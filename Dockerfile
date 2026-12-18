# Signaling server + built web client in one image.
FROM node:24-alpine AS web
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npx vite build

FROM node:24-alpine
WORKDIR /app/server
COPY server/package.json server/package-lock.json ./
RUN npm ci --omit=dev
COPY server/src ./src
COPY --from=web /app/web/dist /app/web/dist
ENV PORT=8080 HOST=0.0.0.0 DATA_DIR=/data WEB_DIR=/app/web/dist
VOLUME /data
EXPOSE 8080
USER node
CMD ["node", "src/index.ts"]
