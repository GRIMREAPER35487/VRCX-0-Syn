# VRCX-0: RAM / VRAM reduction audit

Date: 2026-12-03

**Use case:** the window stays open on the desktop while you're in VR. Background or tray mode doesn't help that, so this list only covers code changes that cut memory while the window is visible.

**How this was done:** five read-only audits of the code, one per area. The top claims were checked by hand in the code. **Nothing here has been measured.** The impact ratings are estimates from reading the code.

---

## VRAM (GPU compositing)

| #   | Where                                                                                                                                                                                  | Change                                                                                                                                                | Size                  |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------- |
| 1   | `src-tauri/src/bootstrap/window.rs:281`: `.transparent(true)` is on by default unless the system frame is enabled. The whole WebView is alpha-blended on every frame.                  | Make the window opaque. Draw rounded corners with CSS or with the Win11 DWM rounded corners. Probably the biggest VRAM win, but needs a visual check. | Medium                |
| 2   | `src/ui/shadcn/dialog.tsx`, `alert-dialog.tsx`, `sheet.tsx`: a full-window backdrop blur sits behind every open dialog.                                                                | Remove the blur and use a slightly darker `bg-black/x`.                                                                                               | 3 class edits         |
| 3   | `src/styles/globals.css:1339`: `.activity-card` uses `blur(24px) saturate(150%)`, and the in-app reduce-effects toggle does not cover it.                                              | Add a `.reduce-effects .activity-card` override, or drop the blur.                                                                                    | 1–2 lines             |
| 4   | `StatusBarFooter.tsx:93` and the sticky header in `VrchatLogTable.tsx:87` are blur bars that are always mounted. The sticky header re-blurs on every scroll frame.                     | Use the solid surface color instead.                                                                                                                  | 2 edits               |
| 5   | `selectableTile.ts` and `FavoriteCardView.tsx:169` put one blur on each grid tile, so cost grows with the number of visible items.                                                     | Use `bg-black/70` instead.                                                                                                                            | One constant + 1 line |
| 6   | `GalleryEmojiImage.tsx:82`: animated emojis loop forever, with no pause when off-screen. `FriendsSidebarFriendRow.tsx:227`: every friend who is traveling gets an animated decoration. | Animate only on hover or while visible (IntersectionObserver), and stop tying the animation to traveling.                                             | Small                 |

Also noted: wallpaper mode (off by default) stacks a full-window `filter` with forced backdrop blur on cards, popovers and table headers (`appearanceService.ts:86,126,136,145,159`). The reduce-effects list (`globals.css:1246-1257`) misses `.bg-card.sticky`, `.bg-muted.sticky` and the table header.

## RAM: frontend and Rust

| #   | Where                                                                                                                                                                                                      | Change                                                                                                       | Size            |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | --------------- |
| 7   | `src/state/vrcNotificationStore.ts`: `notificationRowsCapacity` returns `max(2000, len)`, so the 2000-row cap never trims anything. **This is a bug.**                                                     | Return the constant itself.                                                                                  | 1 line          |
| 8   | `EntityDialogScaffold.tsx:224`: every dialog tab you have visited stays mounted, and `useVisitedTabs` only grows.                                                                                          | Keep only the active tab mounted, or the active tab plus the last one. Check what state the tabs hold first. | Small           |
| 9   | `src/lib/entityQueryCache.ts`: the cosmetics index has gcTime 480 min (8 h) and the inventory template 240 min.                                                                                            | Use about 10–30 min.                                                                                         | 2 numbers       |
| 10  | `DashboardFeedWidget.tsx:316`: every game-log event re-runs a 100-row DB query plus an IPC round trip.                                                                                                     | Remove the count from the effect's dependencies, or throttle it.                                             | A few lines     |
| 11  | `src/repositories/configKeys.ts:22`: `searchLimit` defaults to 50,000 rows sent in a single IPC payload.                                                                                                   | Lower the default, or use the existing `queryFeedPage` cursor.                                               | 1 line / medium |
| 12  | `crates/host-desktop/src/vrchat_log.rs:390`: `read_log_document` reads and parses the whole VRChat log on every call. Logs reach hundreds of MB in long sessions.                                          | Read from a remembered byte offset instead.                                                                  | Medium          |
| 13  | `crates/application-realtime/.../host/feed.rs:19`: `FEED_LIVE_CACHE_MAX_ENTRIES = 10_000`.                                                                                                                 | Lower it to about 2,000.                                                                                     | 1 line          |
| 14  | `crates/persistence/src/database/service.rs`: none of the 5 connections set `cache_size` (SQLite's default is about 2 MB each). The read connections use `temp_store=MEMORY`, which balloons on big sorts. | Set an explicit `cache_size`, and use `temp_store=FILE` on the read connections.                             | 2 lines         |

## Images (RAM, plus VRAM for decoded textures)

| #   | Where                                                                                                                                                                                                                                              | Change                                                                                                                                          | Size                   |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------- |
| 15  | `ScreenshotMetadataPage.tsx:416` preloads 4 full-size neighbour screenshots. `imageDecodeCache.ts:1` keeps up to 6 decoded images and is never cleared on leaving the page. At 4K that is about 33 MB each, so roughly 150–200 MB stays in memory. | Preload only the next screenshot, cap the cache at 2, and clear it on unmount.                                                                  | About 5 lines          |
| 16  | `inventoryHelpers.ts:239`: `getLatestFileUrl` returns the full-size file URL. 80–200px tiles use it in `InventoryPage.tsx:101` (grid not virtualized), `ProfileMediaPanel.tsx` and `UserProfileMediaPicker.tsx:220`.                               | Wrap it in `convertFileUrlToImageUrl(url, 256)`, as `GalleryFileCard.tsx:48` already does. Check that emoji sprite sheets still tile correctly. | 1 line per call site   |
| 17  | `FriendListColumns.tsx:182,190`, `WorldRoomsSidebar.tsx`, `FriendLocationCard.tsx:182`, `FriendsLocationsWorldSection.tsx:74`: 16–24px avatars fetch the 128px rendition.                                                                          | Pass 64, as `FriendsSidebarFriendRow.tsx:93` already does.                                                                                      | 1 line each            |
| 18  | `UserDialogContent.tsx:294`: `userImage(profile, 512)` is used for a 64px header circle.                                                                                                                                                           | Use 128. Check first that click-to-enlarge doesn't depend on that URL.                                                                          | 1 line                 |
| 19  | `UserDialogProfileDecorationImage.tsx:30-57` loads both the static and animated decoration and hides the static one with a class.                                                                                                                  | Render only one of them.                                                                                                                        | About 3 lines          |
| 20  | When a wallpaper is set, it stays decoded at full resolution, and the 96px preview uses the same full image.                                                                                                                                       | Use a rendition scaled to the window size.                                                                                                      | Medium (needs backend) |

Minor: `PlayerListColumns.tsx:69`, `NotificationRowParts.tsx:72` and `FeedTableParts.tsx:172,415` lack `loading="lazy"` / `decoding="async"`.

---

## Suggested order

**First batch:** one or two lines each, cheap to maintain, easy to upstream.

- #7: the notification cap bug.
- #15, #16, #17: images. #16 and #17 likely save the most RAM in daily use.
- #2, #3, #4: blur layers, for VRAM.
- #9, #13, #14: cache sizes.

**Second batch:** bigger wins.

- #1: an opaque window, for VRAM.
- #12: incremental log reading, for Rust RAM.

**Measure before and after** with the same method each time:

- Same page, window open.
- Private working set from `Win32_PerfFormattedData_PerfProc_Process`.
- Dedicated VRAM from the `\GPU Process Memory(*)\Dedicated Usage` counters.

## Already fine

- Feed, friend log and sidebars are virtualized or bounded.
- Moka caches are bounded.
- The image cache is on disk.
- Screenshot thumbnails are 320×180 WebP.
- Profile decorations animate only on hover.
- DevTools are off in release builds, and only one WebView is created.

---

# Part 2: making the WebView itself lighter (window open)

Four more read-only audits were run, and their key claims were checked in the code. Nothing here has been measured.

**Key fact:** while you're in VR, the window is _visible but unfocused_. Chromium/WebView2 does not throttle that state, because its suspend and throttling APIs need the WebView to be hidden. Today the app does nothing different when it loses focus: the only thing that reacts is the title-bar shadow (`globals.css:759-769`).

| #   | What                                                                                                                                                                                                                                                                                                                         | Where                                                                                                                                                                                                                                                                                                                                       | Change                                                                                                                                                                                                                                            | Size           |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------- |
| W1  | **WebView2 `MemoryUsageTargetLevel = Low` when the window loses focus.** It works while the window is visible: Microsoft's docs say scripts keep running and the browser drops caches and trims memory. It must be set back to Normal on focus, and the first click after that may stall briefly while memory pages back in. | Hook into the `Focused` arm at `src-tauri/src/bootstrap/window.rs:403`. Copy the `with_webview -> controller() -> CoreWebView2()` pattern already in `configure_windows_webview_settings` (`window.rs:462`). `webview2-com-sys 0.39.1` has `ICoreWebView2_19` (bindings.rs:41252). Tauri 2.13 does not expose it, though wry has a wrapper. | Add `webview2-com = "0.39"` to src-tauri (it's already in Cargo.lock), then cast to `ICoreWebView2_19` and call `SetMemoryUsageTargetLevel`.                                                                                                      | About 25 lines |
| W2  | **Pause animations while unfocused.**                                                                                                                                                                                                                                                                                        | `src/components/layout/useWindowChromeState.ts` already gets `focused` from Rust.                                                                                                                                                                                                                                                           | Set `html.window-blurred` from it, and add one CSS rule `html.window-blurred * { animation-play-state: paused !important }`. This covers the RGB shine, emoji sprites, pulses and the owner spin.                                                 | About 5 lines  |
| W3  | **Stop the status-bar clock from ticking while unfocused.**                                                                                                                                                                                                                                                                  | `src/components/layout/status-bar/statusBarTicker.ts:17` re-renders the footer every second (`StatusBarFooterParts.tsx:27,38`).                                                                                                                                                                                                             | Skip ticks while the window is blurred, and catch up on focus.                                                                                                                                                                                    | About 5 lines  |
| W4  | Other 1 s timers: one per expiring notification row (`NotificationDrawerRow.tsx:90`), `ChatboxPreviewCard.tsx:29`, `useInviteMessages.ts:83` (every 5 s).                                                                                                                                                                    |                                                                                                                                                                                                                                                                                                                                             | Share one ticker that W3 already gates.                                                                                                                                                                                                           | Small          |
| W5  | **DevKit panel is imported and mounted on every launch.**                                                                                                                                                                                                                                                                    | `src/app/App.tsx:1,12`                                                                                                                                                                                                                                                                                                                      | Use `lazy()`, or include it only in dev builds.                                                                                                                                                                                                   | 2–3 lines      |
| W6  | **Renderer-process flags**                                                                                                                                                                                                                                                                                                   | `src-tauri/src/bootstrap/setup.rs:29` already passes a list of flags through the `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` env var.                                                                                                                                                                                                           | Possible additions: `--disable-features=SpareRendererForSitePerProcess` (drops the spare renderer process), `--renderer-process-limit=1`. Microsoft calls these flags dev-only and subject to change, so measure them and treat them as optional. | 1 line         |

**Check before W6:** the app sets these flags through the env var, but wry also always passes its own browser-arguments option (`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`). Which one wins is unverified. Look at the actual command line of the `msedgewebview2.exe` processes once to confirm which flags are live.

**Ruled out or not worth it:**

- `TrySuspend` and hidden-WebView throttling only work when the WebView is hidden.
- `--disable-gpu`: Microsoft advises against it. It costs CPU and RAM, and the VRAM saving is uncertain.
- `--enable-low-end-device-mode` and `--js-flags` heap caps: unverified on desktop WebView2, with crash risk.
- Language files: only the active language loads.
- Charts, markdown and code highlighting already load on demand.
- `screenshotThumbnailUrlCache` (4000 entries) holds URL strings only, so its memory cost is negligible.

**Suggested order:** W1 + W2 + W3 together (about 35 lines, all keyed on the focus signal that already exists). Measure with the window open and unfocused. Then W5. Then try W6 flags one at a time.

---

# Part 3: "Idle" mode (combines W1–W4)

**Why this is needed:** a focus-only trigger misses one common case. If VRCX-0 was the last window you clicked before putting the headset on, it can stay focused for the whole VR session.

**Rule:** the app is idle when the window is unfocused **or** there has been no input over the window for 60 s. Input means mouse movement, clicks, wheel or keys over the VRCX-0 window itself.

**While idle:**

- WebView2 `MemoryUsageTargetLevel = Low` (W1).
- `html.app-idle` is set, and one CSS rule pauses all animations (W2).
- The status-bar ticker and the other 1 s timers stop (W3, W4).

**Still running:** data keeps arriving, so the feed, friends and notifications stay live. Only visual effects and memory use go down.

**Wake:** any mouse movement over the window, or focusing it, returns everything to normal immediately. The first interaction after a long idle may lag briefly, because WebView2 pages its trimmed memory back in.

**How to build it:**

- Frontend: one hook (e.g. `useAppIdle`) listens for `pointermove`, `pointerdown`, `wheel` and `keydown`, plus the existing `focused` value from `useWindowChromeState.ts`, plus a 60 s timer.
- On each change it toggles `html.app-idle` and calls one new Tauri command (e.g. `app__set_idle(bool)`).
- Rust: the command calls `SetMemoryUsageTargetLevel` through `with_webview`, using the same pattern as `configure_windows_webview_settings` (`window.rs:462`). Add `webview2-com = "0.39"` to src-tauri.
- Put the 60 s in a constant, and later make it a setting.

**Size:** about 40–50 lines, all in one place. This replaces wiring the memory level straight to the focus event.

**Measure:** use the same counters as before (private working set + `GPU Process Memory` dedicated usage). Compare active vs idle, with the window open on the same page.

---

# Estimates: stock vs ours (not measured)

Window open, home page. VRCX and stock VRCX-0 figures were measured earlier; "ours" is an estimate.

|                               | RAM        | VRAM       |
| ----------------------------- | ---------- | ---------- |
| VRCX (measured)               | 324 MB     | 72–92 MB   |
| VRCX-0 stock (measured)       | 213–216 MB | 101–142 MB |
| VRCX-0 + Parts 1–3 (estimate) | 150–185 MB | 70–110 MB  |

- **vs stock VRCX-0:** about 30–65 MB less RAM and 20–40 MB less VRAM (−15 to −30%). Almost no background repainting while idle.
- **vs VRCX:** about half the RAM, and VRAM roughly level, maybe 10–20 MB under if the opaque window and idle mode pay off.
- **VRAM readings are noisy:** stock VRCX-0 measured 101 MB in one run and 142 MB in another. Treat any difference under about 20 MB as unproven until it's measured over several runs.
- **Least certain items:** idle low-memory mode and the opaque window, which make up most of the steady-state saving. Build and measure those first.
- **Long sessions:** stock creeps up about 30–100 MB over hours, from the notification cap bug, the feed cache, kept-mounted tabs and long gcTimes. Ours should stay roughly flat.
- **Heavy pages:** the screenshot viewer, inventory and log reads cut spikes by hundreds of MB.

---

# Part 4 (later): second pass, restructuring while staying on WebView

The first pass is the "fix it" pass: small and upstreamable. A second pass would restructure the app to hold less in the first place.

1. **Make Rust the only owner of the data.** Friends, feed, notifications and game log live in Rust, but the JS heap also holds big copies (stores and query caches). Keep only the visible window in JS and page from Rust as you scroll. This is the biggest RAM win, and it grows with session length.
2. **Have Rust resize images to display size.** Store display-size thumbnails in the image cache, plus a static first frame for animated WebP. The WebView then decodes only small images, and the animated version loads on hover. Saves VRAM and RAM.
3. **Fewer DOM nodes and compositor layers.** Simpler row components, fewer wrappers, and fewer sticky, fixed or transformed elements (each one is a GPU layer).
4. **Unmount pages and dialogs you've left**, and keep their state explicitly instead.
5. **Batch Rust events** (for example one update every 250 ms) to cut JSON parsing and GC churn.
6. **Trim dependencies and split the bundle further.**

**Floor:** WebView2 costs about 80–120 MB with any page loaded, and the Rust backend about 35 MB. VRCX-0 can't go much below about 130–150 MB RAM. Pass 2 might save another 20–50 MB beyond pass 1, mostly by stopping long-session growth rather than lowering the starting number. VRAM gains come mainly from items 2 and 3.

**Cost:** these are real rewrites of shared parts (stores, data flow, row components), so the fork drifts from upstream and merging their updates gets harder. Keep them upstream-friendly, or limit them to the heaviest areas (feed, notifications, friends).

**Order:** pass 1, then measure, then decide on pass 2 using real numbers.

**Lumen note:** Lumen's 53 MB / 21 MB was measured unfinished (waves 1–5). A rough guess for the finished app is 80–150 MB RAM and 30–80 MB VRAM, mostly image textures. That's still below a trimmed VRCX-0, but the gap is smaller than the raw numbers suggest.

---

# Measured results (2026-12-03)

These are release builds without the SteamVR overlay feature (libclang isn't installed), measured one app at a time. RAM is the private working set of the app plus all WebView2 processes. VRAM is dedicated GPU memory.

**Part 1 (branch `perf/memory-pass-1`), home page, window open:** no measurable difference. Stock measured 196–205 MB RAM and patched 199–200 MB. The VRAM gap between runs was larger than any effect of the changes.

**Why VRAM varies from run to run:** all of it sits in the WebView2 GPU process, and it ratchets up with window state changes and never comes back down.

- Fresh launch: 104–113 MB
- Minimized: about 149 MB
- After minimize and restore: about 126 MB
- After maximize and restore: about 177 MB, and it stays there.

**Idle mode (Part 3):**

|                                  | Stock RAM | Stock VRAM | Idle build RAM | Idle build VRAM |
| -------------------------------- | --------- | ---------- | -------------- | --------------- |
| Active, after maximize + restore | 219 MB    | 176 MB     | 219 MB         | 183 MB          |
| Other window focused 45 s        | 214 MB    | 161 MB     | **47 MB**      | **50 MB**       |
| Other window focused 90 s        | 214 MB    | 161 MB     | **67 MB**      | **50 MB**       |
| Focused again 10 s               | 217 MB    | 155 MB     | 115 MB         | 121 MB          |

- **RAM:** much of the drop is memory that WebView2 trimmed or paged out. It comes back on use (115 MB 10 s after refocus) and keeps rising as the app is used.
- **VRAM:** the drop is GPU memory actually released. After waking, VRAM is also below stock, because the ratcheted buffers are gone.
