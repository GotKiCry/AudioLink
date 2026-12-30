# AudioLink User Guide

> For **users**. To change the code, see [`CONTRIBUTING.md`](../../CONTRIBUTING.md); design details live in [`docs/`](../).
> 中文版：[`user-guide.zh-CN.md`](user-guide.zh-CN.md)
>
> **2026-12-17 note**: the migration adds a Windows **NSH shell** installer `AudioLink-setup.exe` (separate app `AudioLink` / `com.gotkicry.audiolink.nsh`, separate data directory `%APPDATA%\com.gotkicry.audiolink.nsh`; it does not overwrite the classic Tauri app), and the Android APK now uses **NSH as its only UI** (the old Compose UI and the "classic UI" switch were removed); opening it shows the connect entry and main action on the first screen without scrolling (see [`docs/86`](../86-android-ui-redesign.md)). The table below still describes the classic Tauri/portable/APK builds; see [`docs/84-nsh-migration-m5.md`](../84-nsh-migration-m5.md) for NSH update status (development test feed/unsigned build) and owner TODOs.

---

## 1. What this is

AudioLink sends the audio already playing on one device to other devices on the same local network, with low
latency. It works both ways (PC ⇄ phone), to several devices at once, and can mix several incoming streams
into one output.

**It only works inside your LAN**: there is no server in the middle, no audio is uploaded anywhere, and no
telemetry leaves your machines.

---

## 2. Which build to install

| Build | Best for | Differences |
|---|---|---|
| **Windows installer** (`AudioLink_*_x64-setup.exe`) | most PC users | installs into Windows, Start Menu and uninstall entry, supports **in-app auto-update** |
| **Portable zip** (`AudioLink_*_x64_portable.zip`) | no-install use, USB sticks | unzip and run, delete the folder to uninstall; updates are manual; no auto-update |
| **Android APK** | phones / tablets | two packages: `arm64-v8a` (most phones) and `armeabi-v7a` (older 32-bit devices). The wrong one fails with "app not installed" |

> The portable build needs **WebView2**: Windows 11 has it built in. On Windows 10, install the
> "Microsoft Edge WebView2 Runtime" once if you are told it is missing (the installer does the same check).

---

## 3. First run: three steps

1. **Put both devices on the same LAN** (same Wi-Fi, or the same router with a cable).
2. **Choose the host on the receiver.** Open Receive, tap **Switch to Receive** if prompted, then select a broadcasting device. On Android, tap + to enter an address such as `192.168.1.23:58290` manually.
3. **Connect and go**: there is no pairing code and no approval step - pick the host on the receiver
   (or type its address) and the connection is established directly.

> **The receiver connects to the host.** Choosing a host and entering a manual address both happen on the listening device.

Only hosts advertise. Receivers browse for hosts and initiate connections. After a host stops advertising, its last entry expires in about 10 seconds.
Android scans in the foreground in Receive mode. Backgrounding stops discovery while existing audio connections continue. Choose "Refresh hosts" to clear old results and restart scanning.
If no host appears, check that both devices are on the same subnet, guest/client isolation is off, and Windows allows AudioLink on private networks.
Discovery uses UDP 58280; audio connections use UDP 58290 by default. Manual address entry remains available.

> **Why there is no pairing code any more**: AudioLink is meant for a local network, where no
> "is this device trustworthy?" decision is needed any more, so the 6-digit pairing code and the trust
> store (allow-list) were removed entirely. **TLS still proves "the peer is the certificate it presents",
> it just no longer decides whether that certificate is worth trusting.** Audio stays encrypted with
> TLS 1.3; what disappeared is the code entry and the allow-list in front of the connection.

> ⚠️ **Who can connect now that there is no authentication?** Any device that can reach this machine on
> the network can connect to the AudioLink QUIC port (UDP 58290 by default) and is treated as a normal peer.
> Whether audio starts by itself **differs between the two ends today**:
>
> - **Desktop** opens in Broadcast. Each receiver that connects automatically gets the PC's system audio. Switch to Receive to end the broadcast.
> - **Android** opens in Receive. Open Broadcast, tap **Switch to Broadcast**, and select an audio source. Streaming starts for each connected receiver when the source is ready.
>
> Either way: do not expose the QUIC port on networks you do not trust.

---

## 4. Streaming and receiving

| Goal | How |
|---|---|
| Send PC audio | Open Broadcast and select this PC on each receiver. Each incoming connection starts streaming automatically |
| Receive audio | Open Receive and select a host. Playback begins when the host starts streaming |
| End one connection | Choose Disconnect on the device row |
| Per-device jitter policy | Choose on each connected device row: Latency first (default, 120 ms jitter cap) or Stability first (250 ms cap, steadier on weak Wi-Fi at the cost of higher latency). A change affects only that device, syncs to the other end automatically (both ends show the same state), never restarts the engine and leaves other devices untouched; saved per device identity across reconnects/restarts |

Audio continues while you browse any tab. To change modes, open the destination tab and select **Switch to Broadcast** or **Switch to Receive**. Switching ends the current connections. On Android, switching to Receive also stops audio capture.

---

## 5. Where the audio comes from (Windows capture)

AudioLink captures the default Windows output device when streaming starts. Set your player to the same output device.

---

## 6. Settings

| Setting | What it does |
|---|---|
| **Interface language** | 中文 / English, applied immediately and remembered across restarts |
| **Start on sign-in** | Launch with Windows |

**Closing the window does not quit the app** - AudioLink lives in the system tray (by design: it may still be
feeding another room). To really quit: right-click the tray icon, then Quit.

---

## 7. Sync groups and multi-source alignment (advanced)

**Sync groups**: on one sender, tick several devices and create a group. All receivers in the group start
playback at the same agreed moment instead of "as soon as data arrives" - that is what makes several rooms
sound simultaneous. "Lead time" is how far ahead that moment is (200 ms by default; more headroom helps on
weak networks).

**Multi-source alignment**: when this machine receives several streams at once (two phones into one PC), the
alignment panel shows each source latest index, estimated index and arrival time, plus the current **spread**
(difference between per-source sample indices). A spread of one frame or less (960 samples / 20 ms) means
aligned.

The "Broadcast common epoch" button makes every sender re-base its index to the same origin. It only exists on
the mixing side, because the receiver is the reference here.

---

## 8. Reading the numbers (telemetry panel)

| Metric | Meaning | Typical |
|---|---|---|
| End-to-end | Estimated capture-to-playback latency | 80-110 ms on Wi-Fi is normal |
| Jitter / p95 | Variation of arrival intervals | lower is better; a large p95 means shaky Wi-Fi |
| Loss | Link-level packet loss | 0% is best; redundant send and NACK compensate |
| Bitrate | Actual send rate | about 320 kbps by default (redundant send included); drops on weak links |
| Buffer level | How many ms the receiver holds to absorb jitter | 20-120 ms; pinned at the cap means heavy jitter |
| Underruns | Times playback ran out of data | fewer is better; steady growth means the link or buffer cannot keep up |

"Export CSV" asks the backend to write the accumulated samples to a CSV file and prints the path - attach it
when reporting a problem.

---

## 9. Where settings and data live

All of it is in your **user profile**, not next to the executable:

```text
%APPDATA%\com.gotkicry.audiolink\
  settings.json         language / start on sign-in / last device
  trust.json            leftover trust-store file from an older build (this version neither reads nor writes it; safe to delete)
  identity\             this device self-signed certificate and key (presented during the TLS handshake to identify this device)
  .window-state.json    window position and size
  logs                  look here when something goes wrong
```

The portable build **shares** this profile with the installer: install first, switch to portable later, and
your settings are still there. To start over, quit the app and delete the whole
`com.gotkicry.audiolink` folder.

> Deleting `identity\` is the same as changing your identity - the other side will see it as a different device next time (new name and short code).

---

## 10. Uninstalling

- **Installer**: Windows Settings, Apps, uninstall (or the Start Menu entry);
- **Portable**: delete the extracted folder; to remove settings too, delete the profile folder from section 9;
- **Android**: long-press the app icon, then uninstall.

---

## 11. When something goes wrong

See [`troubleshooting.en-US.md`](troubleshooting.en-US.md). The most common one first:
**if the two devices are not on the same subnet, they can neither discover nor reach each other** - compare
the first three numbers of both addresses.

---

## 12. Licence and third-party notices

The main branch uses the [MIT + No Capture License (MITNC-1.1)](../../LICENSE). The [v1.1.0-alpha.1 preview](https://github.com/GotKiCry/AudioLink/blob/v1.1.0-alpha.1/LICENSE) uses Apache-2.0. For other releases, see the `LICENSE` file at the corresponding tag.

See [NOTICE](../../NOTICE) for attribution and [third-party notices](../compliance/THIRD-PARTY-NOTICES.md) for each dependency’s licence.

---

## 13. Built / not built (so you do not go looking)

- Android **system audio capture** and microphone input: **implemented** (loopback needs Android 10+, via MediaProjection + AudioPlaybackCapture; microphone via AudioRecord); **on-device acceptance is still outstanding**;
- Android **battery-optimisation guidance**: **implemented** (detection + actionable prompt; only opens the system allowlist, requests no sensitive permission). Android **start-on-boot is deliberately not implemented** — Android 15+ forbids starting a mediaPlayback foreground service from BOOT_COMPLETED (see docs/53-m5-audit.md);
- The Windows installer is **not code-signed**: SmartScreen warns on first run, choose "Run anyway";
- **In-app updates**: available on both desktop and Android (checked **only when you ask**, never downloaded or installed in the background); the first Android update needs you to allow "install unknown apps";
- Across the public internet, iOS and a web client: explicitly out of scope.

---

## 14. Updates

**Updates only happen when you ask.** AudioLink never downloads or installs in the background: being
restarted silently while you are streaming or recording is not acceptable.

**Desktop**: open the "Software update" panel, click **Check for updates**, then **Download and install**.
The installer first winds the session down gracefully, closes AudioLink, runs, and reopens the app.

**Android**: top bar → **Settings** → **Software update** → **Check for updates** → **Download and install**.

- The first Android update asks the system for permission to install apps - grant it, come back, tap **Continue install**;
- After that, some vendors add one more **hand-off confirmation** (e.g. ColorOS asking whether AudioLink may open the installer) - just allow it; that is a system guard, not an error;
- Android only sees **published** releases: a freshly built version that nobody has published yet still shows as "up to date";
- Android can only install over an existing copy from the second version on (Android requires the same signature).

When an update fails, the panel states the reason (cannot reach GitHub, timeout, wrong package). If GitHub is
unreliable on your network, simply retry later.

### Android console

- **Receive** opens by default. Enter the host address (or pick one from the discovered list) and the connection is made - there is no pairing code. Once connected, playback status and disconnect are shown; multiple devices can each be muted, volume-adjusted and disconnected.
- **There is no master volume in the app**: use the phone's volume keys (media volume). The slider in the device row only changes how loud *that one host* is (0-200%) and leaves other apps alone.
- **Broadcast** lets you select the microphone or system audio and grant access. Each receiver starts listening automatically when it connects. Tap a device to view details, adjust its latency policy or disconnect it. Mute affects every receiver. Select Off to stop capture, end all connections and stop advertising.
- **Settings** contains appearance, background activity, updates, open-source licences and collapsed diagnostics. Back returns through each page and preserves your address and scroll position.
