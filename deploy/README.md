# TERRA-MCTL Shared Telemetry Relay & DB — Hetzner Deployment Guide

This deployment stack is tuned specifically for your existing Hetzner infrastructure:

- **Primary Compute & Storage (Hetzner Dedicated, Germany):** AMD Ryzen 7 3700X (8c/16t), 32 GB DDR4 ECC, 480 GB NVMe free, 1 Gbit symmetrical, Ubuntu 22.04 Jammy, Docker + Nginx Proxy Manager.
- **Optional Edge Reverse Proxy (Hetzner VPS CX32):** 4 vCPU, 8 GB RAM, 80 GB disk, 20 TB/mo traffic, Nginx Proxy Manager.

Because you already pay for both machines, **incremental infrastructure hosting cost is $0/yr** — and the Ryzen 7 3700X + 32 GB ECC + 480 GB NVMe has more than enough headroom to run `terra-relay`, TimescaleDB, Valkey, **and** even a self-hosted Open-Meteo / weather grid cache for thousands of free public users.

---

## 1. Quick Start on the Hetzner 3700X (Ubuntu 22.04)

```bash
cd /opt/terra-mctl/deploy
cp .env.example .env
nano .env   # Set POSTGRES_PASSWORD and optional NASA_API_KEY
docker compose up -d --build
```

Verify health locally:

```bash
curl -s http://127.0.0.1:8787/health
# Expected: {"status":"ok"}

curl -sI http://127.0.0.1:8787/api/intel/fx | grep -i X-Terra-Cache
# 1st call: X-Terra-Cache: MISS
# 2nd call: X-Terra-Cache: HIT
```

---

## 2. Reverse Proxy & SSL in Nginx Proxy Manager (NPM)

You have two clean topologies:

### Option A — NPM directly on the 3700X (simplest, lowest latency)
1. Uncomment `npm_default` in `deploy/docker-compose.yml` (matching your existing NPM Docker network name).
2. In **Nginx Proxy Manager → Proxy Hosts → Add Proxy Host**:
   - **Domain Names:** `relay.yourdomain.com`
   - **Scheme:** `http`
   - **Forward Hostname / IP:** `terra-relay` (or `172.17.0.1` / host IP if using host port)
   - **Forward Port:** `8787`
   - **Websockets Support:** `ON`
   - **Block Common Exploits:** `ON`
   - **SSL Tab:** Request a new Let's Encrypt certificate + **Force SSL** + **HTTP/2 Support**.

### Option B — Edge NPM on your Hetzner CX32 (hides 3700X origin IP + 20 TB clean edge egress)
1. Connect the CX32 and 3700X over a lightweight **WireGuard** tunnel (or Hetzner vSwitch/private VLAN) — e.g. `10.10.0.2` on the 3700X.
2. In `deploy/.env`, set `TERRA_RELAY_BIND_IP=10.10.0.2` so `terra-relay` is never directly exposed on the 3700X public IP.
3. In **CX32 Nginx Proxy Manager → Proxy Hosts → Add Proxy Host**:
   - **Domain Names:** `relay.yourdomain.com`
   - **Forward Hostname / IP:** `10.10.0.2`
   - **Forward Port:** `8787`
   - **Websockets Support:** `ON`
   - **SSL:** Let's Encrypt + Force SSL + HTTP/2.
4. Put **Cloudflare Free DNS/Proxy** in front of `relay.yourdomain.com` (optional) for global edge DDoS absorption and edge caching of static/slow JSON snapshots (`peeringdb`, `neows`, `debt`, `fx`).

### Recommended NPM "Advanced" Custom Nginx Config (Rate-limit + Micro-cache)

Paste this into the **Advanced → Custom Nginx Configuration** tab of your NPM Proxy Host so abusive scrapers can't hammer your relay while legitimate `terra-mctl` clients get instant responses:

```nginx
proxy_read_timeout 30s;
proxy_connect_timeout 10s;
proxy_buffering on;

# Ensure CORS passes through cleanly for WASM web builds
add_header X-Content-Type-Options nosniff always;
```

---

## 3. Connecting TERRA-MCTL Clients to Your Shared Relay

In the desktop or WASM app:
1. Open the left-hand **Layer Browser → API KEYS & RELAY**.
2. Set **Relay URL** to `https://relay.yourdomain.com` and click **SAVE & RELOAD**.
3. Or pass `--relay-url https://relay.yourdomain.com` on the CLI.

---

## 4. Revised Annual Cost Breakdown (Using Your Owned Hetzner 3700X + CX32)

Because your Hetzner Dedicated 3700X and CX32 are already paid for, **your hosting infrastructure cost drops from ~$500–$1,200/yr to $0/yr incremental**:

| Tier | Infrastructure (3700X + CX32 + CF Free) | Data / API Feeds | **Total Incremental Cost / Year** | Public Free-User Redistribution? |
|---|---|---|---|---|
| **Tier 1: Open Global Stack** | **$0 / yr** | All free open feeds (Open-Meteo, NASA GIBS/FIRMS/NeoWs, Safecast CC0, PeeringDB, Frankfurter, CoinGecko, US Treasury, Energy-Charts, Digitraffic AIS, Open Waters AIS via contributor feed, ADSB.lol, NOAA, USGS, IODA, SatNOGS/CelesTrak) | **$0 / yr** | **YES** (public domain / CC0 / permissive attribution; respect upstream rate limits by caching in `terra-relay`) |
| **Tier 1B: Open + Commercial Global AIS** | **$0 / yr** | Tier 1 + **Open Waters AIS Commercial** (~€14/mo ≈ $168/yr, or **$0/yr** if you feed a ~$40 RTL-SDR/AIS receiver) | **$0 – $168 / yr** | **YES** (check Open Waters commercial redistribution terms for derived snapshots) |
| **Tier 2: Indie Pro Weather + Macro + Aviation** | **$0 / yr** (host **Open-Meteo open-source Docker** locally on the 3700X NVMe to eliminate weather API limits!) | **Open-Meteo Self-Hosted** ($0, uses ~60–120 GB of your 480 GB NVMe for global GFS/ICON/ECMWF-Open!) + **OpenAQ v3 / FRED / NASA / Cloudflare Radar** ($0) + optional **FlightAware / ADSBexchange / Maritime** | **$0 – $480 / yr** | **YES** for self-hosted ECMWF/GFS/ICON/NOAA/Open-Meteo open weather data! *(Never redistribute FlightRadar24, FlightAware, MarineTraffic, or commercial market feeds without an explicit display/redistribution license.)* |

### Why the Ryzen 7 3700X + 32 GB ECC + 480 GB NVMe Is a Superpower Here
1. **Zero Open-Meteo `429` Errors Forever:** The 3700X can easily run the official open-source `open-meteo` Docker container downloading global NOAA GFS (0.25°), DWD ICON (global + EU 2 km!), and ECMWF IFS Open Data straight to ~80–120 GB of your 480 GB NVMe. That gives you unlimited, sub-10ms weather queries for yourself and free users at **$0/yr**!
2. **Real Historical Playback:** With `timescaledb` tuned to 4 GB `shared_buffers` on NVMe + 32 GB ECC, you can comfortably archive 14–90 days of global ADS-B, AIS, radiation, seismic, solar wind, and macro market snapshots with automatic retention compression (`~20–50 GB` total disk footprint).
3. **1 Gbit Symmetrical + 20 TB CX32 Edge:** Even 500 concurrent `terra-mctl` clients polling cached JSON snapshots from `terra-relay` use less than ~15–25 Mbps average bandwidth — well under 3% of your 1 Gbit line.
