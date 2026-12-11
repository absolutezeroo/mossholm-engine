# Simulating a degraded network

In process, lightyear 0.31 has a conditioner (`LinkConditionerConfig`: latency, jitter, loss; receive side, wall clock, not seedable): see `crates/game_client/src/net/tests/conditions.rs` and the skill `netcode-prediction`. For manual sessions over real sockets, use the system tools: `tc` (Linux), dummynet (macOS), clumsy (Windows).

## Linux: `tc netem`

These commands require root privileges: they require confirmation, and should be avoided on a shared machine. Example on the loopback interface, for a local client and server. Since the loopback is traversed in both directions, the effective RTT is about twice the configured delay.

```sh
# 50 ms ±10 ms delay (≈100 ms RTT), 2 % loss, 1 % duplication, 5 % reordering
sudo tc qdisc add dev lo root netem delay 50ms 10ms distribution normal loss 2% duplicate 1% reorder 5% 50%

# change during the test
sudo tc qdisc change dev lo root netem delay 100ms 20ms loss 5%

# show, then ALWAYS clean up
tc qdisc show dev lo
sudo tc qdisc del dev lo root
```

To avoid degrading the whole loopback, you can target the server's UDP port with a `prio` qdisc and `u32` filters, or run the server in a network namespace or a Docker container and apply netem to its interface.

## Windows: clumsy

1. Download clumsy (open source tool based on WinDivert, which requires administrator rights).
2. Filter: `udp and (udp.DstPort == <server_port> or udp.SrcPort == <server_port>)`.
3. Tick Lag (ms), Drop (%), Out of order, Duplicate, Throttle depending on the scenario.
4. Start the server and the client, then enable clumsy during the session.

## macOS: dummynet (`dnctl` + `pfctl`)

More tedious to set up: see the system documentation. It is often simpler to use Linux in a VM or a container.

## Recommended matrix

| Scenario | RTT | Jitter | Loss | Other |
|---|---|---|---|---|
| Good | 50 ms | ±5 ms | 0 % | — |
| Average | 100 ms | ±20 ms | 1 % | 1 % reordering |
| Bad | 200 ms | ±40 ms | 5 % | 1 % duplication |
| Very bad | 300 ms | ±60 ms | 10 % | loss bursts |

## What to measure

- Prediction corrections per second and average magnitude: they must stay bounded and return to zero after the losses end.
- Reliable channels converge (chat, inventory, block edits: nothing is lost or duplicated).
- Bytes per second per client, and server-side queue memory: no continuous growth.
- Feel: interpolation of other players stays smooth, without frequent teleports.
