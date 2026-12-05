# Agent-style credential forwarding

- **Issue:** [#68]
- **Milestone:** none (future -- post-2.0 or upstream-dependent)

Generalize the SSH-agent pattern: the guest receives a socket that can use a
credential, never the credential itself. Candidates include GPG agent's extra
socket, a Keychain-backed helper, and generic credential-helper sockets.

Blocked on transport today: Apple's CLI exposes host-to-guest socket relays
only through `--ssh`, while `--publish-socket` is deliberately host-initiated.
Evaluate asking upstream for a generic host-to-guest socket relay versus a
long-lived multiplexed connection initiated by the host. Any implementation
must default off and gain its own security trade-off entry.

[#68]: https://github.com/daphnediane/container-distro/issues/68
