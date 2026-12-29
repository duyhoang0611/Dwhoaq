# Dwhoaq — Windows 10/11 PC & Laptop Optimizer

Native Rust desktop utility (`eframe` / `egui` + Win32 API) providing 40 curated hardware-aware optimizations across 6 subsystems with live CPU/RAM telemetry, automatic Restore Point creation, execution logging, and one-click safe revert.

## Highlights
- **40 curated tweaks** across CPU & Scheduler, RAM & Cache, GPU & Display, Network & Ping, Services & Privacy, and Game Booster.
- **Desktop vs. Laptop aware** profiles preserving battery life and thermals.
- **Instant Standby RAM / Cache trim** and real-time resource monitoring.
- **Safety-first rollback**: automatic Restore Point prompt, live logs, and one-click restore defaults.
- **Bilingual UI**: Vietnamese / English.

## Build
```bash
cargo build --release --bin Dwhoaq
```

Author: Bùi Lê Duy Hoàng (DwHoaq) — Informatics Education K49, Quy Nhon University.
