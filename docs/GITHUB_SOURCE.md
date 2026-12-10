# GitHub webhooks and per-channel delivery conditions

Select **GitHub webhook** as a route's source when creating the route. Relayix displays a one-time route key and a `/github/<slug>` payload URL. In the GitHub repository's **Settings → Webhooks**, paste that URL, set the content type to `application/json`, and use the route key as the webhook **Secret**. Select the repository events you want GitHub to send. Relayix responds to GitHub's `ping` event without creating a notification.

GitHub webhook deliveries require a valid `X-Hub-Signature-256` HMAC over the original request body. Relayix also requires `X-GitHub-Event` and `X-GitHub-Delivery`, and uses the delivery ID to deduplicate retries. Invalid signatures never create events. The key is shown only when the route is created or rotated; rotating it requires updating the GitHub webhook Secret. Existing generic routes can be switched to GitHub after rotating their key. The ordinary `/h/<slug>` endpoint remains available with the same key in `X-Relay-Key`.

Relayix derives a readable title and message from GitHub event data. The normalized event also includes `event_type` from `X-GitHub-Event`, `action` from the payload and `repository` from `repository.full_name`, while preserving the original GitHub JSON under `github` for templates and history. `ping` is ignored. Other valid signed event types are accepted with a generic GitHub title when no specialized title is available.

## Recipient conditions

In **Route settings → Delivery conditions**, choose any combination of:

- **Event type**, such as `release` or `pull_request`.
- **Action**, such as `published` or `opened`.
- **Repository**, such as `owner/project`.

All filled conditions for a channel must match, without case sensitivity. Every field is optional. A channel with no conditions receives every event accepted by the route, as before. Conditions are independent for primary and fallback channels. A fallback channel whose condition does not match is not queued if a primary delivery later fails.

Use **Test route → Preview routing and messages** to enter sample event fields and see which channels would receive or skip the event and why, without sending or storing it. The route's minimum priority and incoming JSON validation still apply to the entire event; the existing route tag remains a UI label and never affects delivery.
