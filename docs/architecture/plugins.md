# Plugins: security model

Status: this is the approved design. The contract between plugins and the host exists, as the crate `geppio-plugin-api` ([plugin API](plugin-api.md)): the manifest, the capability vocabulary and the protocol. The broker is being built; until it lands, the application runs no plugin code, reads no plugin manifest and keeps no plugin inventory, and the Plugins panel says that plugins arrive in a future version.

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
- `geppio-plugin-host`: broker, grants store, activity log, lifecycle, budgets and call chains, behind a runtime trait.
- One choke point: `Broker::dispatch(instance, request)` resolves the caller and checks declaration, grant, mode, trust, budget and chain before any host service or other instance is called. No host service is reachable from a runtime any other way.
- Requests, replies and events are plain messages, so a runtime can live in the application's process or in a separate one.
