# Channels, routes and dashboard shortcuts

Channels and Routes each have their own search, filters and sort order. These settings follow the signed-in account across browsers. Reset filters clears the current page's search and filters while keeping its sort order.

## Channels

Search by channel name, integration name, recipient address or Telegram topic ID. Destination discovery uses visible recipient fields only; tokens, passwords, webhook URLs and proxy credentials are excluded. Filter by service, ownership or state:

- **Mine:** the current account owns the channel.
- **Shared with me:** another account owns a visible channel. Administrators may see these channels through their administrative access.
- **Administrator-managed:** the channel has no individual owner.
- **Active:** enabled and currently outside manual pauses or automatic recovery cooldowns.
- **Paused:** enabled with a current manual pause, automatic cooldown or pending recovery probe.
- **Disabled:** the channel is disabled, regardless of its previous health.

The route count includes visible routes using the channel as either a primary or fallback recipient, counting each route once. Select the count to open Routes with only that channel selected and other route filters reset. The integration catalog is collapsed below the list; Add Channel opens channel creation directly.

## Routes

Search by name, slug, tag or visible primary/fallback destination. Combine tag, channel and enabled-state filters. The channel filter includes fallback recipients. Full destination names and route names wrap rather than hiding their distinguishing suffixes; slugs appear below route names. Select a destination to filter routes using that channel, or select a tag to apply its filter.

## Pins and dashboard

Use the star beside a channel or route to pin or unpin it. Each account can pin up to 100 channels and 100 routes independently. Pinned resources appear first in their lists and in dashboard shortcuts, regardless of list filters. Shortcuts have a separate local search. If there are no visible pins, the dashboard shows the four most recently created resources of that type. Removed or inaccessible pins never expose resource details.

The dashboard's four metrics and failed-delivery examples use the selected period. Current channel recovery issues are labeled separately because channel health describes the current configuration. Open a failure to inspect its attempts, review a channel to open its details, or select the failed/retrying metric to open filtered delivery history. The integration catalog, filters, pins and bulk selection do not change resource permissions.

The existing details drawers and action menus retain tests, diagnostics, pause/resume, cloning, access settings, route keys and deletion. Bulk edits retain the existing explicit review step.
