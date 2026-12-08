// The listener: it logs every `news` event of the asker that reaches it.

geppio.endpoints.on(
  { provider: { publisher: "local", id: "acme.asker" }, name: "news", version: 1 },
  (payload) => geppio.log.info(`news: ${JSON.stringify(payload)}`),
);
