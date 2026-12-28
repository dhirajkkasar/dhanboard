# Python and Rust compared: speed, CPU and memory

How Dhanboard (Rust) compares with the Python app it replaced, measured on 2026-12-28 on copies of
a real household's database (over 100 holdings, about 1,700 transactions).
[parity-and-performance.md](parity-and-performance.md) has the earlier run on the made-up demo data.

## In short

- **12× faster** over the ten screens tested, and 29× on the overview's figures.
- **About 15× less CPU** for each request.
- **About 5× less memory** after heavy use.
- In daily use the overview is where it shows. The other pages already answered in under 60 ms.

## Speed

Server time for the data behind each screen, 40 rounds, in milliseconds. Where a screen needs
several calls, their times are added.

| Screen data | Calls (Python / Rust) | Python median | Rust median | Python p95 | Rust p95 | Gain |
| --- | --- | --- | --- | --- | --- | --- |
| Overview figures | 4 / 1 | 127.5 | 4.3 | 130.0 | 4.6 | 29× |
| Goals | 1 / 1 | 51.1 | 2.2 | 55.8 | 2.3 | 23× |
| Net worth history | 1 / 1 | 28.7 | 2.5 | 31.4 | 2.6 | 11× |
| Family | 2 / 1 | 7.8 | 0.7 | 8.0 | 0.8 | 11× |
| Holdings | 1 / 1 | 29.8 | 2.9 | 64.6 | 3.0 | 10× |
| Tax page, 2026-27 | 3 / 1 | 53.7 | 5.8 | 64.1 | 6.0 | 9× |
| Tax page, 2025-26 | 1 / 1 | 12.6 | 2.0 | 47.2 | 2.1 | 6× |
| ITR return | 1 / 1 | 1.2 | 0.4 | 1.4 | 0.5 | 3× |
| Mutual fund detail | 5 / 3 | 7.3 | 3.4 | 7.9 | 3.7 | 2× |
| US stock detail | 5 / 3 | 6.5 | 3.1 | 7.0 | 3.3 | 2× |
| **All ten** | | **326** | **27** | | | **12×** |

Previews of made-up statements, median of 7 rounds:

| Statement | Python | Rust | Gain |
| --- | --- | --- | --- |
| EPF passbook (PDF) | 41.8 ms | 13.3 ms | 3.1× |
| NPS statement (CSV) | 10.2 ms | 5.5 ms | 1.9× |
| PPF statement (CSV) | 7.7 ms | 5.2 ms | 1.5× |
| Mutual fund CAS (PDF) | 14.1 ms | 12.1 ms | 1.2× |
| SBI deposit advice (PDF) | 13.9 ms | 12.1 ms | 1.1× |

## CPU, memory and startup

| | Python | Rust | Gain |
| --- | --- | --- | --- |
| CPU for one Holdings request | 35 ms | 2.3 ms | 15× |
| CPU for one Goals request | 26 ms | 1.8 ms | 14× |
| CPU when idle | about 0 | about 0 | none |
| Memory after starting | 167 MB | 24 MB | 7× |
| Memory after the load test | 230 MB | 49 MB | 5× |
| Peak memory, statement previews included | 246 MB | 64 MB | 4× |
| Start until it answers | 0.66 s | 0.03 s | 23× |
| First overview after a start | 171 ms | 7 ms | 23× |

## Under load

Requests a second, from ApacheBench for 3 seconds, the mean of two rounds. No request failed.

| | Python | Rust | Gain |
| --- | --- | --- | --- |
| Holdings, one at a time | 28 | 401 | 14× |
| Holdings, 8 at once | 9 | 793 | 89× |
| Goals, one at a time | 38 | 516 | 14× |
| Goals, 8 at once | 13 | 866 | 65× |

Python answers fewer requests with 8 at once than one at a time. A household rarely sends that many.

## Size

| | Python | Rust |
| --- | --- | --- |
| To run | 366 MB Python environment, and a separate web app | 28 MB server with the web app built in; 9 MB `dhan` |
| To build | | a full release build took 1 min 42 s; the build folder grew to 6.9 GB (`cargo clean` empties it) |

## How it was measured

- An Apple M4 with 10 cores and 24 GB of memory, in normal use, with both servers running side by side on
  their own copies of the same data. Rounds alternated between the two.
- Python 3.11 ran as it did at home: uvicorn, one process. Rust was the release build.
- Times are from the client, over a new connection for each call. CPU is the server process's own time,
  and memory its resident size, both from `ps`; peak memory is what the system reported at exit.

## What it does not cover

- The browser's own work, and prices fetched from the internet.
- Calls that overlap: a browser sends some of a screen's calls together, where here they ran one
  after another. The gap on screens with several Python calls may be smaller in the browser.
- Battery life: both servers use almost no CPU when idle.
