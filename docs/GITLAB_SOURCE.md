# GitLab webhooks and per-channel delivery conditions

Select **GitLab webhook** as the source when creating a route. Relayix displays a one-time route key and a `/gitlab/<slug>` URL. Add that URL in the GitLab project's **Settings → Webhooks** and select the events to send. Group webhooks can use the same endpoint.

For GitLab 19.1 or later, generate a **Signing token** in GitLab and paste the `whsec_…` value into the route's **GitLab signing token** field. Relayix stores it as a protected credential and verifies the HMAC-SHA256 signature over the original request body, message ID and timestamp. Signed mode requires `webhook-id`, `webhook-timestamp` within five minutes and `webhook-signature`; a plain secret header cannot bypass it. To rotate the signing token, generate a new one in GitLab and update the route field. Set the token in both systems before sending further events.

For older GitLab installations, paste the route key into GitLab's **Secret token** field instead. Relayix compares `X-Gitlab-Token` in constant time. The route key is displayed only when the route is created or rotated; update GitLab's Secret token after rotation. Existing generic routes can be switched to GitLab after rotating their route key, or by supplying a GitLab signing token. The ordinary `/h/<slug>` endpoint remains available with the route key in `X-Relay-Key`.

Relayix requires `X-Gitlab-Event` and a delivery ID (`webhook-id`, `Idempotency-Key` or `X-Gitlab-Event-UUID`). Retries with the same ID are deduplicated. It normalizes the event name to `event_type` (for example `merge_request`, `push`, `tag_push`, `release`), the payload's action or status to `action`, and `project.path_with_namespace` to `repository`. The original GitLab JSON remains available under `gitlab` for templates and history. Unknown authenticated GitLab event types receive a generic title.

In **Route settings → Delivery conditions**, set any combination of event type, action and repository for each primary or fallback channel. All three are optional. A channel with no conditions receives every accepted event. Use **Test route → Preview routing and messages** to see which channels would receive or skip a sample event and why, without sending it.

GitLab's [webhook setup](https://docs.gitlab.com/user/project/integrations/webhooks/) describes signing tokens and delivery headers. Its [event reference](https://docs.gitlab.com/user/project/integrations/webhook_events/) lists the payload fields and event types.
