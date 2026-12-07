# Plugins: security model

Status: this is the approved design. The contract between plugins and the host exists, as the crate `geppio-plugin-api` ([plugin API](plugin-api.md)): the manifest, the capability vocabulary and the protocol. The host crate `geppio-plugin-host` holds the grants, their stored file ([data](data.md#plugin-grants)), the activity log and the authority check ([Grants](#grants)), and the broker that dispatches what instances send ([The broker](#the-broker)); the lifecycle of instances, the remaining budgets and the runtime trait are being built. Until they land, the application runs no plugin code, reads no plugin manifest, keeps no plugin inventory and does not use the host crate, and the Plugins panel says that plugins arrive in a future version.

## Guarantees

1. **Isolation by default.** A plugin cannot reach another plugin's data, files, secrets or resources, and cannot learn which other plugins exist.
2. **Sharing is explicit on both sides and approved by the user.** A call from plugin C to an endpoint of plugin P is delivered only if P declared the exposure, C declared that it consumes it, and the user granted that exact pair.
3. **No indirect path.** What a plugin marks protected is not reachable through an intermediary, a host service, the disk or the timing of host events.
4. **Grants are per capability, visible, revocable and logged.** Denial and revocation never crash the application.
5. **A plugin that was denied a capability stays denied**, even if its code is hostile.

## Identity

A plugin installation is (publisher key or local folder, plugin id, installation id). Data and grants bind to the installation. The broker creates each running instance and stamps every call with its identity; identity claimed in a payload is ignored. The interface shows three separate facts: provenance, isolation and granted access.

## Capabilities

A plugin starts with computation and its own storage, nothing else. Every other effect is a capability: a named host operation with a scope, declared in the manifest with a purpose.

| Tier | Granted | Examples |
| --- | --- | --- |
| 0 Built-in | always | own key/value data within a quota, logging, coarse timers |
| 1 Standard | shown once when the user enables the plugin | notifications, a status item, clipboard write, contributing a widget or command |
| 2 Sensitive | asked at first use, on a user gesture, with a scope chosen by the user | a file or folder the user picks, reading or writing the project, network requests to declared hosts, the plugin's own secrets, consuming another plugin's exposure |
| 3 Advanced | only while advanced mode is on for that plugin, then one by one | folder grants outside the project, network hosts not declared in the manifest, staying alive in the background, larger budgets |
| Never | no mode, no grant | another plugin's data or secrets, the application's profile or grants, clipboard reading, generic process or shell execution, raw file or socket access, native code, synthesized input, drawing over host chrome, changing its own grants or modes |

Effective authority = manifest declaration ∩ user grants ∩ advanced mode ∩ project trust ∩ the policy of the hosting app.

## Sharing between plugins

- Endpoint kinds: `command`, `service`, `event`; each has a name and a version from 1 to 255.
- Both manifests declare the edge; the user grants each directed pair.
- The provider receives the caller's identity from the broker.
- Capability handles are per-instance and mean nothing in another plugin.
- While B handles a call from C, a call from B to a protected exposure of P is delivered only if every plugin in the chain holds its own grant.
- Granting access to a protected exposure requires the user to acknowledge who can call the grantee. Data already delivered cannot be recalled; the guarantee is that no path exists that the user did not see and approve.
- Host services are never a path: clipboard is write-only, notifications are attributed and one-way, there is no global event bus, plugins cannot list other plugins, and logs, storage and temporary space are per plugin.
- File capabilities resolve through the path authority with a deny-set (profile, plugin stores, grants, application folder) checked by file identity.
- Revocation is immediate: grants are checked at every dispatch; calls in flight end with `Revoked`, late replies are dropped, subscriptions end.

## Advanced mode

A per-plugin switch that makes Tier 3 capabilities grantable; it grants nothing by itself. It lives only in host-drawn settings: a dialog names the plugin, its provenance and what becomes possible, and confirms after a short delay. A plugin cannot open, pre-fill or confirm it, cannot synthesize input and cannot draw over it. Permission requests are accepted only on a user gesture inside the plugin's own visible view; repeated denial moves the request to settings. Unused advanced grants expire after 30 days, sensitive ones after 90. Turning the mode off revokes every Tier 3 grant.

## Grants

How `geppio-plugin-host` keeps the model above (`src/geppio-plugin-host/src/grant/`, `authority/`):

- **What a grant is.** One per installation and capability of tier 1 to 3 (tier 0 is never granted), or per installation and directed pair (an edge to one endpoint of one provider installation). It remembers exactly what the person saw: the scope as the contract writes it, the purposes (for an edge, the consumer's and the provider's) and, for an edge, whether the endpoint was protected. It records who gave it: only the person in this version; an assembly as a source is reserved. It lasts once (until its first use), for the session, or until revoked; only the last is stored ([data](data.md#plugin-grants)). The person can give a narrower scope than the declared one, never a wider.
- **Expiry.** A sensitive grant (tier 2, every edge) unused for 90 days ends, an advanced one (tier 3) unused for 30 days, counted from its last use by the clock the caller gives; one millisecond past the span, it no longer counts. A use is recorded as the moment it happened, and a grant that waits or has expired cannot be used, so a use never revives it. A time later than now (a clock set back, a forged file) is brought back to now when the grants are loaded and at every expiry pass, so after a clock was set back a grant can outlive its span by at most the size of that step; a clock that jumped forward ends the grants unused for their span on the new clock, and they stay ended if it comes back.
- **Effective authority** is one pure function, checked in the contract's order (its design §4.4): declared by the caller, in the caller's own manifest (`notDeclared`); for tier 3, advanced mode on (`tier`); a grant that counts: the caller's own, not waiting, not expired, for the purposes the manifests hold now, and for an edge the pair to the provider's current installation, not approved as protected for an endpoint that no longer is (`noGrant`; a provider that is not installed gives the same answer); for an edge, the provider still exposing the endpoint (`notDeclared`); workspace trust for what needs it (`trust`; nothing in API 1.0 does); the hosting app's policy, which only narrows (`policy`). For a capability with a scope, what a grant allows is the narrower of the granted and the declared scope, compared with `within` (never by the order of lists); when neither lies within the other it allows nothing. The answer says that scope, or the one the request named within it, and it is the scope to apply. Deciding changes nothing; a request with an effect is authorized, which decides and spends the grant in one step, so a grant for once allows one request.
- **A changed purpose**, as the owner decided: when an update changes the purpose of a capability, a consumption or an exposure, the grants for that item alone wait for the person's confirmation and count as not given, with the same answer as a missing grant, even if the purpose changes back; every other grant and the rest of the plugin go on. For an exposure, the grants that wait are those of its consumers for that endpoint. Confirming takes what the manifests hold now; declining ends the grant. A manifest that changed while the host was not running is compared at every decision and, when the plugin is loaded, the grants it no longer matches wait: a changed purpose, an item no longer declared (so an item that comes back needs the person), an endpoint no longer protected that the person approved protected.
- **Updates** keep a grant only for an item kept with the same publisher: an item removed, widened (an exposure that stops being protected included) or added ends its grants, an item whose key changed (a version bump) is removed and added, and another publisher keeps nothing. An update that adds or widens a capability or a consumption, or changes the publisher, turns advanced mode off.
- **Uninstalling and installing again.** An uninstall ends every grant the installation holds or provides and its advanced mode. The host may give a plugin installed again its earlier installation id, so its own data comes back; its grants and advanced mode never do: a load keeps only the grants and modes of installations the host has, so what an interrupted uninstall left is dropped. A plugin loaded from a folder with the id of an uninstalled one starts with nothing.
- **Changes come only from the host:** giving, revoking, confirming, declining and the advanced mode are methods of the host's grant store and of the broker's host API that no protocol message reaches; a request only spends the grant it used. A grant or a mode the hosting app's policy forbids is refused when it is given, not only when it is used.
- **The activity log** of an installation is two rings of 256 entries, kept apart so a plugin that fills one cannot push the other out, both in memory and never with contents: the changes of its grants and mode (time, capability or edge, a grant given, ended, waiting or confirmed, the mode turned on or off), and the broker's decisions on its requests (allowed, denied and why, refused by a budget, invalid, unavailable), identical decisions in a row kept as one entry with a count and the times of the first and the last.

## The broker

How `geppio-plugin-host` dispatches (`src/geppio-plugin-host/src/broker/`):

- **One door.** A runtime hands the broker bytes. `Broker::dispatch(instance, bytes, now)` reads them with that instance's own channel, so only a frame that channel accepted is acted on, in that instance's sequence of ids; the caller is the installation the broker created the instance for, never anything in the frame. The services (the plugin's own data, its log, its timers) are private to the crate and act only on a `Permit`, which only the authorization makes, for one request, and which names the caller they act for. Each of these is proven by a test or a compile-fail example.
- **The order of a request's checks:** the rate budget (every request takes its share, one the channel refused included, and the rate is answered before anything else); the channel's own refusals (`invalid`, a value too large); the effective authority ([Grants](#grants)); for a call, the chain; the pending budgets, the storage quota (a value over 65,536 bytes as the host writes it, or a store past 1,024 keys or 1 MiB, is `budgetExceeded`/`storage`) and the timers; whether the target runs. The authority is decided first and the grant spent only once every check passed, so a refused request spends no grant for once. Every request's decision is recorded.
- **Calls between plugins** reach the provider's running instance with the true immediate caller and a call id its own channel gives when the instance takes the call, so a provider numbers exactly the calls it received and can answer no other. A command returns no data in either direction: its caller gets `null`, or `failed` without the provider's message. A provider's answer too large for its caller answers the caller `budgetExceeded`/`messageSize` and counts as answered; any answer after a call ended for its caller (answered, cancelled, timed out at 5 s or the caller's shorter deadline, revoked, or its provider ended, which answers `unavailable`) is dropped; a call withdrawn before the provider took it never reaches it. A caller has at most 32 calls pending; a provider serves or has waiting at most 64, the next caller gets `unavailable`.
- **Chains** are the host's: a request carries the callers of the calls its instance took and has not answered itself, and their own chains, and, while it handles an endpoint event, the event's provider and that provider's chain. A caller that stops waiting (it cancels, times out, ends or loses its grant) stays in the chain of the plugin still working for it until that plugin answers the call or ends (64 such calls each, then their union until the instance ends), so a caller cannot choose when it leaves. A call to a plugin already in its chain, or along a chain of eight plugins, is refused (`chain`); a call to a protected endpoint is refused unless every plugin of the chain itself consumes it and holds its own grant for the session or until revoked (a grant for once allows its holder's own call, never one through a deputy), each such grant counting as used. The stated residual risk is only this: a plugin that has already answered a call and calls later, or keeps data it received, is not caught.
- **Events** an instance emits are checked against its own declaration only and answered `null` whoever receives them; each consumer that may receive one has it queued (16 per consumer and endpoint, the oldest dropped and counted in the next one's `dropped`), and its delivery is authorized again when the consumer's instance takes it. Under a policy without edges an emit succeeds and reaches nobody. Before an instance sent `started`, only its first frame and replies reach it.
- **Revocation is immediate:** after any change of grants, modes, the policy, trust or the installed plugins, every call in flight and every subscription is decided again as if made now. A call made with a grant for once, which the call spent, is held to every other step (the caller's declaration, the provider still exposing the endpoint, trust, the policy, the chain) and also ends when any grant of the caller for that edge ends. A call that no longer counts ends with `revoked`, its provider gets `cancel` and its late reply is dropped; a subscription that no longer counts loses its queued events.
- **Saves** that take authority away (revoking, declining, advanced mode off, uninstalling, an update that ended grants) wait for the disk at most a bound the host sets, so the caller learns whether they are on disk; the others are queued on the writer. A save that fails, and a grants file that could not be read, are reported as typed problems for the application to show.
- **A plugin's own data and log** belong to the whole installation (publisher, plugin id and installation id): an update that changes the publisher (another plugin) finds none of them, and an installation id once given to a plugin is refused to another. Updating a plugin drops its queued events and timers; uninstalling also drops the events it emitted. Each installation keeps its own list of ended instances, and instance ids are never given twice.
- **Not yet** (the next step): starting an instance on demand, idle suspension, timers firing, Stop, Pause and Disable with their effects on timers, the raised budgets, the computation and memory budgets, the log's drop limit, the runtime trait. A plugin's own data is kept for the host's run; keeping it on disk is a format of its own, to be decided.

## Background plugins

Activation is event-driven: a command, an exposure call, a visible view, a registered timer, or startup when declared. An instance with no view and no pending work is suspended after 30 seconds and recreated on the next event. Without a view a plugin can use its grants, serve calls, post attributed notifications and update its status item; it cannot open windows, take focus or ask for consent.

| Budget | Default |
| --- | --- |
| Memory per instance | 32 MiB |
| Computation per event | interrupted at 2 s |
| Timer interval | 1 s without a view |
| Host calls | 60 per second |
| Message size | 256 KiB |
| Own data | 1 MiB |
| Pending calls between plugins | 32 per caller, 64 per provider, 5 s deadline |
| Manifest, code bundle | 16 KiB, 2 MiB |

Exceeding a budget ends that event with an error for that plugin only; three failures in ten minutes suspend it. The plugin manager lists running plugins with their resource use and Stop, Pause and Disable.

## Structure

- `geppio-plugin-api`: manifest, capability names and scopes, protocol messages, error codes, budgets and the declaration file for authors ([plugin API](plugin-api.md)). A public contract from the first published beta.
- `geppio-plugin-host`: broker, grants store, activity log, lifecycle, budgets and call chains, behind a runtime trait. Built so far: installations, the grants store and its file, the activity log, the authority check and the broker's dispatch with calls, chains, events and revocation.
- One choke point: `Broker::dispatch(instance, request)` resolves the caller and checks declaration, grant, mode, trust, budget and chain before any host service or other instance is called. No host service is reachable from a runtime any other way.
- Requests, replies and events are plain messages, so a runtime can live in the application's process or in a separate one.
