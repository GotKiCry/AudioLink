import { Button, TitleBar } from "nsh/base";
import {
  Scroll,
  Storage,
  Text,
  View,
  appInfo,
  computed,
  cleanup,
  effect,
  locale as currentLocale,
  mount,
  openUrl,
  signal,
  windowSize,
  type JSX,
} from "nsh";
import {
  Application,
  Tray,
  Window,
  currentWindow,
  displays,
} from "nsh/desktop";
import { setLocale, t } from "nsh/i18n";
import {
  checkForUpdate,
  downloadUpdate,
  installAndRestart,
  shellInfo,
  type AppUpdate,
} from "nsh/updater";
import { Bridge, Core } from "audiolink-nsh-bridge";
import { isWideWidth, type } from "./src/design";
import {
  formatFrames,
  formatSeconds,
  kbpsFromBps,
  msFromUs,
  percentFromX100,
  ribbonLevel,
} from "./src/format";
import { SignalRibbon } from "./src/ui/SignalRibbon";
import {
  WINDOW_STATE_KEY,
  fitPlacement,
  parseSavedPlacement,
} from "./src/windowState";
import trayIcon from "./assets/tray.svg";

type ViewId = "broadcast" | "receive" | "settings";
type LocalePref = "system" | "zh-CN" | "en";
type UpdatePhase =
  | "idle"
  | "checking"
  | "uptodate"
  | "available"
  | "downloading"
  | "ready"
  | "installing"
  | "error";

const LOCALE_KEY = "audiolink.nsh.ui.locale.v1";

const buttonPrimary =
  "items-center justify-center rounded-(--radius-control) bg-primary active:bg-primary/90 hover:bg-primary/95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const buttonSecondary =
  "items-center justify-center rounded-(--radius-control) bg-secondary active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const navRow =
  "h-8 flex-row items-center rounded-[8px] px-3 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring";
const rowButton =
  "h-11 md:h-7 flex-row items-center px-3 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const settingRow =
  "min-h-8 flex-row items-center justify-between gap-3 rounded-[8px] px-1 py-1 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";

function formatError(error: unknown): string {
  if (error && typeof error === "object") {
    const value = error as { name?: string; code?: string; message?: string };
    const parts = [value.name, value.code, value.message].filter(
      (part): part is string => typeof part === "string" && part.length > 0,
    );
    if (parts.length > 0) return parts.join(" · ");
  }
  return String(error);
}

/**
 * Restores and persists the main window placement (mode + bounds) via NSH
 * Storage. `fitPlacement` keeps off-screen or oversized saved rectangles on
 * today's displays, falling back to the primary display.
 */
function WindowStateSync() {
  const win = currentWindow();
  const ready = signal(false);

  effect(() => {
    let started = false;
    if (started) return;
    started = true;
    Storage.getItem(WINDOW_STATE_KEY)
      .then((raw) => {
        const saved = parseSavedPlacement(raw);
        const fitted = fitPlacement(saved, displays());
        if (fitted) win.setPlacement(fitted);
      })
      .catch(() => {})
      .finally(() => ready.set(true));
  });

  const placementJson = computed(() => {
    const state = win.state();
    return state ? JSON.stringify(state.placement) : "";
  });

  effect(() => {
    if (!ready()) return;
    const json = placementJson();
    if (!json) return;
    Storage.setItem(WINDOW_STATE_KEY, json).catch(() => {});
  });

  return <View style={{ width: 0, height: 0 }} />;
}

function App() {
  const view = signal<ViewId>("broadcast");
  const wide = computed(() => isWideWidth(windowSize().width));
  const quitting = signal(false);
  Core.start();
  const snapshot = signal(Core.snapshot());
  const protocolSummary = Bridge.protocolConstants();
  const settingsInfo = signal(Core.settings());
  const logsInfo = signal(Core.logs());
  const localePref = signal<LocalePref>("system");
  const autostart = signal(false);
  const autostartKnown = signal(false);
  const autostartBusy = signal(false);
  const autostartError = signal("");
  const importConfirm = signal(false);
  const importMessage = signal("");
  const logAction = signal("");
  const updatePhase = signal<UpdatePhase>("idle");
  const updateInfo = signal<AppUpdate | null>(null);
  const updateError = signal("");
  const updateProgress = signal(0);
  const info = shellInfo();
  const packagedVersion = info.version;
  const currentVersion = info.version ?? appInfo().version ?? "0.1.0";

  effect(() => {
    const timer = setInterval(() => snapshot.set(Core.snapshot()), 250);
    cleanup(() => clearInterval(timer));
  });

  // Language preference (default follows the system locale).
  effect(() => {
    let started = false;
    if (started) return;
    started = true;
    const forced = Core.e2eConfig().locale;
    const apply = (next: LocalePref) => {
      localePref.set(next);
      setLocale(next === "system" ? null : next);
    };
    Storage.getItem(LOCALE_KEY)
      .then((raw) => {
        if (forced === "en" || forced === "zh-CN" || forced === "system") {
          apply(forced);
        } else if (raw === "system" || raw === "zh-CN" || raw === "en") {
          apply(raw);
        }
      })
      .catch(() => {
        if (forced === "en" || forced === "zh-CN" || forced === "system") {
          apply(forced);
        }
      });
  });

  const chooseLocale = (next: LocalePref) => {
    localePref.set(next);
    setLocale(next === "system" ? null : next);
    Storage.setItem(LOCALE_KEY, next).catch(() => {});
    Core.logClient(`locale set ${next}`);
  };

  const focusMainWindow = () => {
    const win = Window.get("main");
    if (win) {
      win.show();
      win.focus();
    } else {
      setTimeout(() => {
        Window.get("main")?.focus();
      }, 120);
    }
  };

  const quitApp = () => {
    if (quitting()) return;
    quitting.set(true);
    const result = Core.shutdown(2000);
    Core.logClient(
      `quit requested: ran=${result.ran} elapsedMs=${result.elapsedMs} timedOut=${result.timedOut} error=${result.error}`,
    );
    Application.quit();
  };

  // Single instance / reopen: bring the existing main window back.
  effect(() => {
    const stopSecond = Application.on("secondInstance", (launch) => {
      Core.logClient(
        `secondInstance args=${JSON.stringify(launch.args)} cwd=${launch.cwd}`,
      );
      focusMainWindow();
    });
    const stopReopen = Application.on("reopen", () => {
      focusMainWindow();
    });
    const stopQuit = Application.on("quit", () => {
      if (!quitting()) {
        const result = Core.shutdown(1500);
        Core.logClient(
          `quit event shutdown: ran=${result.ran} elapsedMs=${result.elapsedMs} timedOut=${result.timedOut}`,
        );
      }
    });
    cleanup(() => {
      stopSecond();
      stopReopen();
      stopQuit();
    });
  });

  const toggleBroadcast = () => {
    Core.setBroadcast(!snapshot().broadcasting);
    snapshot.set(Core.snapshot());
  };
  const toggleLoopback = () => {
    if (snapshot().loopback.active || snapshot().loopback.phase === "running") {
      Core.stopLoopback();
    } else {
      Core.startLoopback();
    }
    snapshot.set(Core.snapshot());
  };

  const audioLevel = computed(() => {
    const s = snapshot();
    return ribbonLevel(
      Math.max(s.capture.peak, s.playout.peak, s.loopback.playoutPeak),
    );
  });

  const statusText = computed(() => {
    const s = snapshot();
    if (s.phase === "starting" || s.phase === "stopped" || s.phase === "") {
      return t("app.badge_starting");
    }
    if (s.phase === "error") return t("app.badge_error");
    if (s.loopback.active) return t("status.loopback");
    if (s.receiving) {
      const incoming = s.peers.find(
        (peer) => peer.streaming && !peer.sending && !peer.isLoopback,
      );
      return t("status.receiving", {
        name: incoming ? incoming.name || incoming.addr : "—",
      });
    }
    if (s.broadcasting) {
      if (s.broadcastTargets > 0) {
        return t("status.broadcasting", { count: s.broadcastTargets });
      }
      return t("status.waiting_peer");
    }
    return s.peers.length > 0 ? t("status.paused") : t("status.idle");
  });

  const statusLive = computed(() => {
    const s = snapshot();
    return s.audioFlowing && s.phase === "running";
  });

  const statusError = computed(() => {
    const s = snapshot();
    return s.phase === "error" || s.error.length > 0;
  });

  const badgeText = computed(() => {
    const phase = snapshot().phase;
    if (phase === "running") return t("app.badge_ready");
    if (phase === "starting" || phase === "stopped" || phase === "") {
      return t("app.badge_starting");
    }
    return t("app.badge_error");
  });

  // Tray: derived scalars keep Tray.set from re-running on every 250 ms poll.
  const trayStatus = computed(() => {
    const s = snapshot();
    if (s.phase === "error") return t("app.badge_error");
    if (s.phase !== "running") return t("app.badge_starting");
    if (s.loopback.active) return t("tray.status_loopback");
    if (s.receiving) return t("tray.status_receiving");
    if (s.broadcasting) {
      return s.broadcastTargets > 0
        ? t("tray.status_broadcasting", { count: s.broadcastTargets })
        : t("tray.status_waiting");
    }
    return s.peers.length > 0 ? t("tray.status_paused") : t("tray.status_idle");
  });
  const trayBroadcasting = computed(() => snapshot().broadcasting);
  const trayCanToggle = computed(() => snapshot().phase === "running");
  const trayTooltip = computed(() => `AudioLink NSH · ${trayStatus()}`);

  effect(() => {
    const status = trayStatus();
    const broadcasting = trayBroadcasting();
    const canToggle = trayCanToggle();
    Tray.set({
      icon: trayIcon,
      tooltip: trayTooltip(),
      onClick: () => focusMainWindow(),
      menu: [
        { label: t("tray.show"), onSelect: () => focusMainWindow() },
        {
          label: broadcasting ? t("tray.pause") : t("tray.start"),
          disabled: !canToggle,
          onSelect: () => {
            Core.setBroadcast(!broadcasting);
            snapshot.set(Core.snapshot());
          },
        },
        { label: `${t("tray.status")} · ${status}`, disabled: true },
        { type: "separator" },
        { label: t("tray.quit"), onSelect: () => quitApp() },
      ],
    });
  });

  const readAutostart = async () => {
    try {
      const enabled = await Application.launchAtLogin();
      autostart.set(enabled);
      autostartKnown.set(true);
      autostartError.set("");
    } catch (error) {
      autostartKnown.set(true);
      autostartError.set(formatError(error));
    }
  };

  const toggleAutostart = async (enabled: boolean) => {
    autostartBusy.set(true);
    try {
      await Application.setLaunchAtLogin(enabled);
      const actual = await Application.launchAtLogin();
      autostart.set(actual);
      autostartKnown.set(true);
      autostartError.set("");
      Core.logClient(`autostart requested=${enabled} actual=${actual}`);
    } catch (error) {
      const text = formatError(error);
      autostartError.set(text);
      Core.logClient(`autostart failed: ${text}`);
      try {
        autostart.set(await Application.launchAtLogin());
      } catch {
        // keep previous known value
      }
    } finally {
      autostartBusy.set(false);
    }
  };

  const refreshSettings = () => {
    settingsInfo.set(Core.settings());
    logsInfo.set(Core.logs());
  };

  const openView = (id: ViewId) => {
    view.set(id);
    if (id === "settings") {
      setTimeout(() => {
        refreshSettings();
        void readAutostart();
      }, 0);
    }
  };

  const toggleLowLatency = () => {
    settingsInfo.set(Core.setLowLatency(!settingsInfo().lowLatency));
  };

  const confirmImportLegacy = () => {
    const result = Core.importLegacyIdentity();
    importConfirm.set(false);
    importMessage.set(
      result.ok
        ? t("settings.import_done", { id: result.identityIdShort })
        : `${t("settings.logs_action_failed", { message: result.message })}`,
    );
    refreshSettings();
  };

  const openLogFolder = () => {
    const result = Core.openLogDir();
    logAction.set(
      result.ok
        ? result.message
        : t("settings.logs_action_failed", { message: result.message }),
    );
  };

  const exportLogBundle = () => {
    const result = Core.exportLogs();
    logAction.set(
      result.ok
        ? t("settings.logs_export_ok", {
            bytes: `${result.bytes}`,
            path: result.path,
          })
        : t("settings.logs_action_failed", { message: result.message }),
    );
    logsInfo.set(Core.logs());
  };

  const runUpdateCheck = async () => {
    updatePhase.set("checking");
    updateError.set("");
    updateInfo.set(null);
    updateProgress.set(0);
    const feedUrl = Core.updateFeedUrl();
    try {
      const found = await checkForUpdate({
        url: feedUrl,
        locale: currentLocale(),
      });
      Core.logClient(
        `update check url=${feedUrl} found=${found ? found.version : "none"}`,
      );
      if (found) {
        updateInfo.set(found);
        updatePhase.set("available");
      } else {
        updatePhase.set("uptodate");
      }
    } catch (error) {
      const text = formatError(error);
      updatePhase.set("error");
      updateError.set(text);
      Core.logClient(`update check failed: ${text}`);
    }
  };

  const runUpdateDownload = async () => {
    const found = updateInfo();
    if (!found) return;
    updatePhase.set("downloading");
    updateProgress.set(0);
    try {
      await downloadUpdate(({ received, total }) => {
        if (total && total > 0) {
          updateProgress.set(
            Math.min(100, Math.round((received / total) * 100)),
          );
        }
      });
      updatePhase.set("ready");
      Core.logClient(`update downloaded version=${found.version}`);
    } catch (error) {
      const text = formatError(error);
      updatePhase.set("error");
      updateError.set(text);
      Core.logClient(`update download failed: ${text}`);
    }
  };

  const runUpdateInstall = async () => {
    const found = updateInfo();
    if (!found) return;
    updatePhase.set("installing");
    const shutdown = Core.shutdown(2000);
    Core.logClient(
      `update install version=${found.version} shutdownMs=${shutdown.elapsedMs} timedOut=${shutdown.timedOut}`,
    );
    try {
      await installAndRestart();
      updatePhase.set("error");
      updateError.set("installAndRestart returned without restarting");
    } catch (error) {
      const text = formatError(error);
      updatePhase.set("error");
      updateError.set(text);
      Core.logClient(`update install failed: ${text}`);
    }
  };

  const openUpdatePage = () => {
    const found = updateInfo();
    if (!found) return;
    openUrl(found.url).catch((error) => {
      updateError.set(formatError(error));
    });
  };

  const peerStateText = (state: string, streaming: boolean) => {
    if (streaming) return t("devices.state_streaming");
    switch (state) {
      case "handshaking":
        return t("devices.state_handshaking");
      case "degraded":
        return t("devices.state_degraded");
      case "reconnecting":
        return t("devices.state_reconnecting");
      case "failed":
        return t("devices.state_failed");
      case "idle":
        return t("devices.state_idle");
      default:
        return state || t("devices.state_idle");
    }
  };

  const peerName = (peer: { name: string; addr: string; isLoopback: boolean }) =>
    peer.isLoopback ? t("devices.loopback_name") : peer.name || peer.addr;

  const metrics = computed(() => {
    const m = snapshot().metrics;
    if (!m.hasStream) {
      return [
        { id: "rtt", label: t("metric.rtt"), value: "—" },
        { id: "loss", label: t("metric.loss"), value: "—" },
        { id: "buffer", label: t("metric.buffer"), value: "—" },
        { id: "underruns", label: t("metric.underruns"), value: "—" },
      ];
    }
    return [
      {
        id: "rtt",
        label: t("metric.rtt"),
        value: msFromUs(m.rttUs),
      },
      {
        id: "loss",
        label: t("metric.loss"),
        value: percentFromX100(m.lossPctX100),
      },
      {
        id: "buffer",
        label: t("metric.buffer"),
        value: msFromUs(m.bufferLevelUs),
      },
      {
        id: "underruns",
        label: t("metric.underruns"),
        value: `${m.underruns}`,
      },
    ];
  });

  const metricDetail = computed(() => {
    const s = snapshot();
    const m = s.metrics;
    if (!m.hasStream) return t("metric.empty");
    const name = m.peerName || t("devices.loopback_name");
    return `${t("metric.peer", { name })} · ${t("metric.meta", {
      bitrate: kbpsFromBps(m.bitrateBps),
      frame: `${m.frameMs}`,
    })}`;
  });

  const incomingPeers = computed(() =>
    snapshot()
      .peers.filter((peer) => peer.streaming && !peer.sending && !peer.isLoopback),
  );

  const ribbonLabel = computed(() =>
    snapshot().audioFlowing ? t("a11y.ribbon_live") : t("a11y.ribbon_idle"),
  );

  const errorBlock = (
    <If when={snapshot().error.length > 0}>
      <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-1">
        <Text class="text-danger font-semibold" style={type("footnote")}>
          {t("errors.title")}
        </Text>
        <Text class="text-danger" style={type("callout")}>
          {snapshot().error}
        </Text>
      </View>
    </If>
  );

  const noticeBlock = (
    <If when={snapshot().notice.length > 0}>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {snapshot().notice}
      </Text>
    </If>
  );

  const statusRow = (
    <View class="flex-row items-center gap-2">
      <If
        when={statusLive()}
        else={
          <If
            when={statusError()}
            else={<View class="size-2 rounded-full border border-muted-foreground" />}
          >
            <View class="size-2 rounded-full bg-danger" />
          </If>
        }
      >
        <View class="size-2 rounded-full bg-signal" />
      </If>
      <Text
        class="font-semibold"
        style={type("body")}
        classList={{
          "text-signal": statusLive(),
          "text-danger": statusError() && !statusLive(),
          "text-muted-foreground": !statusLive() && !statusError(),
        }}
      >
        {statusText()}
      </Text>
    </View>
  );

  const metricGrid = (
    <View class="gap-2">
      <View class="grid grid-cols-2 md:grid-cols-4 gap-px overflow-hidden rounded-(--radius-card) bg-border">
        <Each of={metrics()} key={(m) => m.id}>
          {(m) => (
            <View class="bg-card gap-1 p-4">
              <Text class="text-muted-foreground" style={type("footnote")}>
                {m().label}
              </Text>
              <Text class="text-foreground tabular-nums font-semibold" style={type("title2")}>
                {m().value}
              </Text>
            </View>
          )}
        </Each>
      </View>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {metricDetail()}
      </Text>
    </View>
  );

  const deviceList = (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-foreground font-semibold" style={type("title3")}>
          {t("devices.title")}
        </Text>
        <Text class="text-muted-foreground tabular-nums" style={type("callout")}>
          {t("devices.count", { count: snapshot().peers.length })}
        </Text>
      </View>
      <If
        when={snapshot().peers.length > 0}
        else={
          <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-0.5">
            <Text class="text-foreground font-semibold" style={type("body")}>
              {t("devices.none_title")}
            </Text>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("devices.none_body")}
            </Text>
          </View>
        }
      >
        <View class="overflow-hidden rounded-(--radius-card) bg-card">
          <Each of={snapshot().peers} key={(peer) => peer.idHex}>
            {(peer) => (
              <View class="flex-row items-center gap-3 border-b border-border px-4 py-3 last:border-b-0 md:py-2">
                <View class="flex-1 min-w-0 gap-0.5">
                  <View class="flex-row items-center gap-2">
                    <Text class="text-foreground font-semibold" style={type("body")}>
                      {peerName(peer())}
                    </Text>
                    <If when={peer().isLoopback}>
                      <Text class="text-muted-foreground" style={type("footnote")}>
                        {peer().addr}
                      </Text>
                    </If>
                  </View>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${peer().idShort} · ${peer().addr}${peer().streaming ? ` · ${kbpsFromBps(peer().bitrateBps)}` : ""}`}
                  </Text>
                </View>
                <View class="flex-row items-center gap-2">
                  <View
                    class="size-2 rounded-full"
                    classList={{
                      "bg-signal": peer().streaming,
                      "bg-danger": peer().state === "failed",
                      "bg-muted-foreground":
                        !peer().streaming && peer().state !== "failed",
                    }}
                  />
                  <Text
                    style={type("footnote")}
                    classList={{
                      "text-signal": peer().streaming,
                      "text-danger": peer().state === "failed",
                      "text-warn": peer().state === "degraded" || peer().state === "reconnecting",
                      "text-muted-foreground":
                        !peer().streaming &&
                        peer().state !== "failed" &&
                        peer().state !== "degraded" &&
                        peer().state !== "reconnecting",
                    }}
                  >
                    {peerStateText(peer().state, peer().streaming)}
                  </Text>
                  <If when={!peer().isLoopback}>
                    <Button
                      onPress={() => {
                        Core.disconnect(peer().idHex);
                        snapshot.set(Core.snapshot());
                      }}
                      class={`${rowButton} rounded-[8px]`}
                    >
                      <Text class="text-foreground" style={type("footnote")}>
                        {t("devices.disconnect")}
                      </Text>
                    </Button>
                  </If>
                </View>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );

  const discoveredList = (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("discovered.title")}
      </Text>
      <If
        when={snapshot().discovered.length > 0}
        else={
          <View class="rounded-(--radius-card) bg-card px-4 py-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("discovered.none")}
            </Text>
          </View>
        }
      >
        <View class="overflow-hidden rounded-(--radius-card) bg-card">
          <Each of={snapshot().discovered} key={(host) => `${host.idShort}|${host.addr}`}>
            {(host) => (
              <View class="flex-row items-center gap-3 border-b border-border px-4 py-3 last:border-b-0 md:py-2">
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-foreground font-semibold" style={type("body")}>
                    {host().name}
                  </Text>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${host().addr} · ${host().platform}`}
                  </Text>
                </View>
                <Button
                  onPress={() => {
                    if (!host().connected && host().compatible) {
                      Core.connect(host().addr);
                      snapshot.set(Core.snapshot());
                    }
                  }}
                  disabled={host().connected || !host().compatible}
                  class={`${rowButton} rounded-[8px]`}
                >
                  <Text
                    classList={{
                      "text-foreground": !host().connected && host().compatible,
                      "text-muted-foreground": host().connected || !host().compatible,
                    }}
                    style={type("footnote")}
                  >
                    {host().connected
                      ? t("discovered.connected")
                      : host().compatible
                        ? t("discovered.connect")
                        : t("discovered.incompatible")}
                  </Text>
                </Button>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );

  const loopbackRunning = computed(() => {
    const phase = snapshot().loopback.phase;
    return snapshot().loopback.active || phase === "running";
  });

  const loopbackBusy = computed(() => {
    const phase = snapshot().loopback.phase;
    return phase === "starting" || phase === "stopping";
  });

  const loopbackText = computed(() => {
    const s = snapshot();
    switch (s.loopback.phase) {
      case "starting":
        return t("loopback.starting");
      case "stopping":
        return t("loopback.stopping");
      case "error":
        return t("loopback.error", { error: s.loopback.error });
      case "running":
        return t("loopback.active", {
          seconds: formatSeconds(s.loopback.elapsedMs),
          frames: formatFrames(s.capture.frames),
          played: formatFrames(s.loopback.playedFrames),
        });
      default:
        if (s.loopback.lastStopMs > 0) {
          return t("loopback.stopped", { ms: `${s.loopback.lastStopMs}` });
        }
        return t("loopback.off");
    }
  });

  const loopbackSection = (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("loopback.title")}
      </Text>
      <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-3">
        <Text class="text-muted-foreground" style={type("footnote")}>
          {t("loopback.body")}
        </Text>
        <View class="flex-row items-center gap-2">
          <View
            class="size-2 rounded-full"
            classList={{
              "bg-signal": loopbackRunning() && snapshot().audioFlowing,
              "bg-danger": snapshot().loopback.phase === "error",
              "bg-muted-foreground":
                snapshot().loopback.phase !== "error" &&
                !(loopbackRunning() && snapshot().audioFlowing),
            }}
          />
          <Text
            class="flex-1 min-w-0"
            style={type("footnote")}
            classList={{
              "text-signal": loopbackRunning() && snapshot().audioFlowing,
              "text-danger": snapshot().loopback.phase === "error",
              "text-muted-foreground":
                snapshot().loopback.phase !== "error" &&
                !(loopbackRunning() && snapshot().audioFlowing),
            }}
          >
            {loopbackText()}
          </Text>
          <Button
            onPress={toggleLoopback}
            disabled={loopbackBusy() || snapshot().phase !== "running"}
            class={`h-11 md:h-8 flex-row px-4 ${buttonSecondary}`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
              {loopbackRunning() ? t("loopback.stop") : t("loopback.start")}
            </Text>
          </Button>
        </View>
      </View>
    </View>
  );

  const footerNotes = (
    <View class="gap-1">
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.protocol", { summary: protocolSummary })}
      </Text>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.realtime")}
      </Text>
    </View>
  );

  const broadcastBody = (
    <View class="gap-5">
      <If when={wide()}>
        <View class="flex-row items-start gap-4">
          <View class="flex-1 min-w-0 gap-1">
            <Text class="text-foreground" style={type("largeTitle")}>
              {t("source.system")}
            </Text>
            <Text class="text-muted-foreground" style={type("body")}>
              {`${snapshot().nodeName || t("node.starting")} · ${snapshot().codecSummary}`}
            </Text>
          </View>
          <Button
            onPress={toggleBroadcast}
            disabled={snapshot().phase === "error"}
            class={`h-8 flex-row px-4 ${buttonPrimary}`}
          >
            <Text class="text-primary-foreground font-semibold" style={type("callout")}>
              {snapshot().broadcasting ? t("action.pause") : t("action.start")}
            </Text>
          </Button>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={snapshot().audioFlowing}
          level={audioLevel()}
          height={wide() ? 128 : 104}
          label={ribbonLabel()}
        />
        {statusRow}
      </View>

      {errorBlock}
      {noticeBlock}

      <If when={!wide()}>
        <Button
          onPress={toggleBroadcast}
          disabled={snapshot().phase === "error"}
          class={`h-12 w-full flex-row ${buttonPrimary}`}
        >
          <Text class="text-primary-foreground font-semibold" style={type("headline")}>
            {snapshot().broadcasting ? t("action.pause") : t("action.start")}
          </Text>
        </Button>
      </If>

      {metricGrid}
      {deviceList}
      {loopbackSection}
      {discoveredList}
      {footerNotes}
    </View>
  );

  const receiveBody = (
    <View class="gap-5">
      <If when={wide()}>
        <View class="gap-1">
          <Text class="text-foreground" style={type("largeTitle")}>
            {t("nav.receive")}
          </Text>
          <Text class="text-muted-foreground" style={type("body")}>
            {snapshot().receiving
              ? t("receive.playing")
              : t("status.waiting_host")}
          </Text>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={snapshot().receiving}
          level={audioLevel()}
          height={wide() ? 112 : 104}
          label={ribbonLabel()}
        />
        <View class="flex-row items-center gap-2">
          <View
            class="size-2 rounded-full"
            classList={{
              "bg-signal": snapshot().receiving,
              "bg-muted-foreground": !snapshot().receiving,
            }}
          />
          <Text
            class="font-semibold"
            style={type("body")}
            classList={{
              "text-signal": snapshot().receiving,
              "text-muted-foreground": !snapshot().receiving,
            }}
          >
            {snapshot().receiving ? t("receive.playing") : t("status.waiting_host")}
          </Text>
        </View>
      </View>

      {errorBlock}
      {noticeBlock}

      <View class="rounded-(--radius-card) bg-card px-4 py-4 gap-2">
        <If
          when={incomingPeers().length > 0}
          else={
            <View class="gap-1">
              <Text class="text-foreground font-semibold" style={type("headline")}>
                {t("receive.empty_title")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("receive.empty_body")}
              </Text>
            </View>
          }
        >
          <Each of={incomingPeers()} key={(peer) => peer.idHex}>
            {(peer) => (
              <View class="flex-row items-center gap-3">
                <View class="size-2 rounded-full bg-signal" />
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-foreground font-semibold" style={type("body")}>
                    {peer().name || peer().addr}
                  </Text>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${peer().addr} · ${peerStateText(peer().state, peer().streaming)} · ${kbpsFromBps(peer().bitrateBps)}`}
                  </Text>
                </View>
                <Text class="text-signal font-semibold" style={type("footnote")}>
                  {`${peer().bufferLevelUs > 0 ? msFromUs(peer().bufferLevelUs) : "—"}`}
                </Text>
              </View>
            )}
          </Each>
        </If>
        <View class="gap-0.5">
          <Text class="text-muted-foreground" style={type("footnote")}>
            {snapshot().playoutDevice
              ? t("receive.output", { device: snapshot().playoutDevice })
              : t("receive.auto_note")}
          </Text>
          <If when={snapshot().playout.frames > 0}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("receive.frames", { frames: formatFrames(snapshot().playout.frames) })}
            </Text>
          </If>
        </View>
      </View>

      {footerNotes}
    </View>
  );

  const settingsSection = (
    title: string,
    body: JSX.Element,
    subtitle?: string,
  ) => (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" role="header" style={type("title3")}>
        {title}
      </Text>
      <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-3">
        <If when={subtitle != null && subtitle!.length > 0}>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {subtitle ?? ""}
          </Text>
        </If>
        {body}
      </View>
    </View>
  );

  const lowLatencySourceText = computed(() => {
    const source = settingsInfo().lowLatencySource;
    if (source === "legacy-tauri-import") return t("settings.low_latency_source_legacy");
    if (source === "nsh-settings") return t("settings.low_latency_source_nsh");
    return t("settings.low_latency_source_default");
  });

  const legacyPresent = computed(() => settingsInfo().legacyExists);
  const canImportLegacy = computed(() => settingsInfo().legacyHasIdentity);

  const updateStatusText = computed(() => {
    switch (updatePhase()) {
      case "checking":
        return t("settings.update_checking");
      case "uptodate":
        return t("settings.update_up_to_date", { version: currentVersion });
      case "available": {
        const found = updateInfo();
        return found
          ? t("settings.update_available", {
              version: found.version,
              current: currentVersion,
            })
          : "";
      }
      case "downloading":
        return t("settings.update_downloading", {
          percent: `${updateProgress()}`,
        });
      case "ready": {
        const found = updateInfo();
        return found
          ? t("settings.update_ready", { version: found.version })
          : "";
      }
      case "installing":
        return t("settings.update_installing");
      case "error":
        return t("settings.update_error", { error: updateError() });
      default:
        return "";
    }
  });

  const updateBusy = computed(
    () =>
      updatePhase() === "checking" ||
      updatePhase() === "downloading" ||
      updatePhase() === "installing",
  );

  const settingsBody = (
    <View class="gap-5">
      <View class="gap-1">
        <Text class="text-foreground" style={type("largeTitle")}>
          {t("settings.title")}
        </Text>
        <Text class="text-muted-foreground" style={type("body")}>
          {t("settings.subtitle")}
        </Text>
      </View>

      {settingsSection(
        t("settings.general_title"),
        <View class="gap-3">
          <View class="gap-1">
            <Text class="text-foreground font-semibold" style={type("body")}>
              {t("settings.close_to_tray_title")}
            </Text>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("settings.close_to_tray_body")}
            </Text>
          </View>
          <View class="h-px bg-border" />
          <Button
            onPress={() => {
              if (!autostartBusy() && autostartKnown()) {
                void toggleAutostart(!autostart());
              }
            }}
            disabled={autostartBusy() || !autostartKnown()}
            role="switch"
            accessibilityState={{ checked: autostart(), disabled: autostartBusy() || !autostartKnown() }}
            accessibilityLabel={t("settings.autostart_title")}
            class={`${settingRow} w-full`}
          >
            <View class="flex-1 min-w-0 gap-1">
              <Text class="text-foreground font-semibold" style={type("body")}>
                {t("settings.autostart_title")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("settings.autostart_body")}
              </Text>
            </View>
            <View class="rounded-full bg-muted px-3 py-1">
              <Text
                class="font-semibold"
                style={type("footnote")}
                classList={{
                  "text-signal": autostart(),
                  "text-muted-foreground": !autostart(),
                }}
              >
                {!autostartKnown()
                  ? t("settings.autostart_loading")
                  : autostart()
                    ? t("settings.autostart_on")
                    : t("settings.autostart_off")}
              </Text>
            </View>
          </Button>
          <If when={autostartError().length > 0}>
            <Text class="text-danger" style={type("footnote")}>
              {t("settings.autostart_error", { error: autostartError() })}
            </Text>
          </If>
          <View class="h-px bg-border" />
          <Button
            onPress={toggleLowLatency}
            role="switch"
            accessibilityState={{ checked: settingsInfo().lowLatency }}
            accessibilityLabel={t("settings.low_latency_title")}
            class={`${settingRow} w-full`}
          >
            <View class="flex-1 min-w-0 gap-1">
              <Text class="text-foreground font-semibold" style={type("body")}>
                {t("settings.low_latency_title")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("settings.low_latency_body")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {lowLatencySourceText()}
              </Text>
            </View>
            <View class="rounded-full bg-muted px-3 py-1">
              <Text
                class="font-semibold"
                style={type("footnote")}
                classList={{
                  "text-signal": settingsInfo().lowLatency,
                  "text-muted-foreground": !settingsInfo().lowLatency,
                }}
              >
                {settingsInfo().lowLatency
                  ? t("settings.autostart_on")
                  : t("settings.autostart_off")}
              </Text>
            </View>
          </Button>
        </View>,
      )}

      {settingsSection(
        t("settings.language_title"),
        <View class="gap-2">
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.language_body")}
          </Text>
          <View class="flex-row gap-2">
            {(
              [
                ["system", t("settings.language_system")],
                ["zh-CN", t("settings.language_zh")],
                ["en", t("settings.language_en")],
              ] as [LocalePref, string][]
            ).map(([value, label]) => (
              <Button
                onPress={() => chooseLocale(value)}
                selected={localePref() === value}
                class={`h-8 flex-row px-3 ${buttonSecondary}`}
                classList={{ "bg-accent": localePref() === value }}
              >
                <Text
                  style={type("callout")}
                  classList={{
                    "text-foreground font-semibold": localePref() === value,
                    "text-muted-foreground": localePref() !== value,
                  }}
                >
                  {label}
                </Text>
              </Button>
            ))}
          </View>
        </View>,
      )}

      {settingsSection(
        t("settings.data_title"),
        <View class="gap-3">
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.data_core_dir", { path: settingsInfo().coreDataDir })}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.data_log_dir", { path: settingsInfo().logDir })}
          </Text>
          <View class="h-px bg-border" />
          <Text class="text-foreground" style={type("callout")}>
            {legacyPresent()
              ? t("settings.legacy_found", { path: settingsInfo().legacyDir })
              : t("settings.legacy_missing", { path: settingsInfo().legacyDir })}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.legacy_detail", {
              settings: settingsInfo().legacyHasSettings
                ? t("settings.legacy_yes")
                : t("settings.legacy_no"),
              identity: settingsInfo().legacyHasIdentity
                ? t("settings.legacy_yes")
                : t("settings.legacy_no"),
            })}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.legacy_identity_nsh", {
              id: settingsInfo().identityIdShort || "—",
            })}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.legacy_identity_old", {
              id: settingsInfo().legacyIdentityIdShort || "—",
            })}
          </Text>
          <If when={!importConfirm()}>
            <View class="flex-row items-center gap-2">
              <Button
                onPress={() => {
                  importMessage.set("");
                  importConfirm.set(true);
                }}
                disabled={!canImportLegacy()}
                class={`h-8 flex-row px-3 ${buttonSecondary}`}
              >
                <Text
                  class="font-semibold"
                  style={type("callout")}
                  classList={{
                    "text-secondary-foreground": canImportLegacy(),
                    "text-muted-foreground": !canImportLegacy(),
                  }}
                >
                  {t("settings.import_legacy")}
                </Text>
              </Button>
            </View>
          </If>
          <If when={importConfirm()}>
            <View class="gap-2 rounded-[10px] border border-border px-3 py-2">
              <Text class="text-foreground" style={type("callout")}>
                {t("settings.import_confirm_title")}
              </Text>
              <View class="flex-row gap-2">
                <Button
                  onPress={confirmImportLegacy}
                  class={`h-8 flex-row px-3 ${buttonPrimary}`}
                >
                  <Text class="text-primary-foreground font-semibold" style={type("callout")}>
                    {t("settings.import_confirm")}
                  </Text>
                </Button>
                <Button
                  onPress={() => importConfirm.set(false)}
                  class={`h-8 flex-row px-3 ${buttonSecondary}`}
                >
                  <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
                    {t("settings.import_cancel")}
                  </Text>
                </Button>
              </View>
            </View>
          </If>
          <If when={importMessage().length > 0}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {importMessage()}
            </Text>
          </If>
        </View>,
      )}

      {settingsSection(
        t("settings.logs_title"),
        <View class="gap-3">
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.logs_body")}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {logsInfo().files.length > 0
              ? t("settings.logs_files", {
                  files: logsInfo()
                    .files.map((file) => `${file.name} (${file.size} B)`)
                    .join(", "),
                })
              : t("settings.logs_none")}
          </Text>
          <View class="flex-row gap-2">
            <Button
              onPress={openLogFolder}
              class={`h-8 flex-row px-3 ${buttonSecondary}`}
            >
              <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
                {t("settings.open_log_dir")}
              </Text>
            </Button>
            <Button
              onPress={exportLogBundle}
              class={`h-8 flex-row px-3 ${buttonSecondary}`}
            >
              <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
                {t("settings.export_logs")}
              </Text>
            </Button>
          </View>
          <If when={logAction().length > 0}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {logAction()}
            </Text>
          </If>
        </View>,
      )}

      {settingsSection(
        t("settings.update_title"),
        <View class="gap-3">
          <Text class="text-foreground font-semibold" style={type("body")}>
            {t("settings.update_current", { version: currentVersion })}
          </Text>
          <If when={packagedVersion == null}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("settings.update_dev")}
            </Text>
          </If>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.update_hint")}
          </Text>
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("settings.update_feed", { url: settingsInfo().updateFeedUrl })}
          </Text>
          <View class="flex-row items-center gap-2">
            <Button
              onPress={() => {
                void runUpdateCheck();
              }}
              disabled={updateBusy()}
              class={`h-8 flex-row px-3 ${buttonSecondary}`}
            >
              <Text
                class="font-semibold"
                style={type("callout")}
                classList={{
                  "text-secondary-foreground": !updateBusy(),
                  "text-muted-foreground": updateBusy(),
                }}
              >
                {updatePhase() === "checking"
                  ? t("settings.update_checking")
                  : t("settings.update_check")}
              </Text>
            </Button>
            <If when={updatePhase() === "available"}>
              <Button
                onPress={() => {
                  const found = updateInfo();
                  if (found?.canInstall === false) {
                    openUpdatePage();
                  } else {
                    void runUpdateDownload();
                  }
                }}
                class={`h-8 flex-row px-3 ${buttonPrimary}`}
              >
                <Text class="text-primary-foreground font-semibold" style={type("callout")}>
                  {updateInfo()?.canInstall === false
                    ? t("settings.update_open_release")
                    : t("settings.update_download", {
                        version: updateInfo()?.version ?? "",
                      })}
                </Text>
              </Button>
            </If>
            <If when={updatePhase() === "ready"}>
              <Button
                onPress={() => {
                  void runUpdateInstall();
                }}
                class={`h-8 flex-row px-3 ${buttonPrimary}`}
              >
                <Text class="text-primary-foreground font-semibold" style={type("callout")}>
                  {t("settings.update_install")}
                </Text>
              </Button>
            </If>
          </View>
          <If when={updateStatusText().length > 0}>
            <View class="flex-row items-start gap-2">
              <View
                class="mt-1 size-2 rounded-full"
                classList={{
                  "bg-signal": updatePhase() === "ready" || updatePhase() === "uptodate",
                  "bg-danger": updatePhase() === "error",
                  "bg-warn": updatePhase() === "available",
                  "bg-muted-foreground":
                    updatePhase() === "idle" ||
                    updatePhase() === "checking" ||
                    updatePhase() === "downloading" ||
                    updatePhase() === "installing",
                }}
              />
              <Text
                class="flex-1 min-w-0"
                style={type("footnote")}
                classList={{
                  "text-danger": updatePhase() === "error",
                  "text-foreground":
                    updatePhase() !== "error" && updatePhase() !== "idle",
                  "text-muted-foreground": updatePhase() === "idle",
                }}
              >
                {updateStatusText()}
              </Text>
            </View>
          </If>
          <If when={updateInfo()?.notes != null && updateInfo()!.notes!.length > 0}>
            <View class="gap-1">
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("settings.update_notes")}
              </Text>
              <Text class="text-foreground" style={type("callout")}>
                {updateInfo()?.notes ?? ""}
              </Text>
            </View>
          </If>
        </View>,
      )}
    </View>
  );

  const mainContent = (
    <If when={view() === "broadcast"} else={<If when={view() === "receive"} else={settingsBody}>{receiveBody}</If>}>
      {broadcastBody}
    </If>
  );

  const navButton = (id: ViewId, label: string) => (
    <Button
      onPress={() => openView(id)}
      selected={view() === id}
      class={`${navRow} w-full`}
      classList={{ "bg-accent": view() === id }}
    >
      <Text
        style={type("body")}
        classList={{
          "text-foreground font-semibold": view() === id,
          "text-muted-foreground": view() !== id,
        }}
      >
        {label}
      </Text>
    </Button>
  );

  const compactTab = (id: ViewId, label: string) => (
    <Button
      onPress={() => openView(id)}
      selected={view() === id}
      role="tab"
      class="h-12 flex-1 flex-row items-center justify-center focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Text
        class="font-semibold"
        style={type("footnote")}
        classList={{
          "text-accentink": view() === id,
          "text-muted-foreground": view() !== id,
        }}
      >
        {label}
      </Text>
    </Button>
  );

  // Non-interactive evidence hooks (all disabled unless the corresponding
  // environment variable is set by the evidence scripts). They exercise the
  // same code paths as the Settings buttons without touching mouse/keyboard.
  let e2eQuitArmed = false;
  let e2eStarted = false;
  effect(() => {
    if (e2eStarted) return;
    e2eStarted = true;
    const e2e = Core.e2eConfig();
    Core.logClient(
      `shell started version=${currentVersion} packaged=${packagedVersion != null} feed=${Core.updateFeedUrl()} locale=${currentLocale()}`,
    );
    if (e2e.openSettings) {
      openView("settings");
    }
    if (
      e2e.autostartMode === "read" ||
      e2e.autostartMode === "on" ||
      e2e.autostartMode === "off"
    ) {
      void (async () => {
        try {
          const before = await Application.launchAtLogin();
          let after = before;
          if (e2e.autostartMode !== "read") {
            const target = e2e.autostartMode === "on";
            await Application.setLaunchAtLogin(target);
            after = await Application.launchAtLogin();
          }
          Core.logClient(
            `autostart autotest mode=${e2e.autostartMode} before=${before} after=${after}`,
          );
        } catch (error) {
          Core.logClient(
            `autostart autotest failed: ${formatError(error)}`,
          );
        }
      })();
    }
    if (e2e.updateMode === "check" || e2e.updateMode === "install") {
      void (async () => {
        const feedUrl = Core.updateFeedUrl();
        Core.logClient(
          `update autotest begin mode=${e2e.updateMode} url=${feedUrl} current=${currentVersion}`,
        );
        try {
          const found = await checkForUpdate({
            url: feedUrl,
            locale: currentLocale(),
          });
          if (!found) {
            Core.logClient(
              `update autotest result=up_to_date version=${currentVersion}`,
            );
          } else if (e2e.updateMode === "check") {
            Core.logClient(
              `update autotest result=available version=${found.version} current=${currentVersion} canInstall=${found.canInstall}`,
            );
          } else {
            Core.logClient(
              `update autotest result=available version=${found.version}; downloading`,
            );
            await downloadUpdate(({ received, total }) => {
              if (total && total > 0 && received >= total) {
                Core.logClient("update autotest progress=100%");
              }
            });
            Core.logClient(`update autotest downloaded version=${found.version}`);
            const shutdown = Core.shutdown(2000);
            Core.logClient(
              `update autotest pre-install shutdownMs=${shutdown.elapsedMs} timedOut=${shutdown.timedOut}`,
            );
            await installAndRestart();
            Core.logClient("update autotest install_returned_without_restart");
          }
        } catch (error) {
          Core.logClient(
            `update autotest result=error error=${formatError(error)}`,
          );
        }
      })();
    }
    if (e2e.autoQuitMs > 0) {
      setTimeout(() => quitApp(), e2e.autoQuitMs);
    }
  });

  effect(() => {
    const s = snapshot();
    if (!Core.e2eConfig().quitAfterSelftest || e2eQuitArmed) return;
    if (
      (s.loopback.phase === "off" && s.loopback.lastStopMs > 0) ||
      s.loopback.phase === "error"
    ) {
      e2eQuitArmed = true;
      Core.logClient(
        `selftest finished: loopback=${s.loopback.phase} lastStopMs=${s.loopback.lastStopMs}; quitting`,
      );
      setTimeout(() => quitApp(), 400);
    }
  });

  return (
    <Window
      id="main"
      titleBar={{ style: "hidden", height: 40 }}
      closeOnPress={false}
      onClosePress={() => {
        Core.logClient("window close -> hidden to tray");
        const win = Window.get("main");
        if (win) win.hide();
      }}
    >
      <View class="flex-1 bg-background text-foreground">
        <WindowStateSync />
        <If
          when={wide()}
          else={
            <View class="flex-1 bg-background">
              <View class="flex-1">
                <Scroll class="flex-1">
                  <View
                    class="gap-5 px-5 pb-6"
                    style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}
                  >
                    <View class="flex-row items-start justify-between gap-3">
                      <View class="flex-1 min-w-0 gap-1">
                        <Text class="text-foreground" style={type("largeTitle")}>
                          {view() === "broadcast"
                            ? t("nav.broadcast")
                            : view() === "receive"
                              ? t("nav.receive")
                              : t("nav.settings")}
                        </Text>
                        <Text class="text-muted-foreground" style={type("callout")}>
                          {view() === "broadcast"
                            ? `${snapshot().nodeName || t("node.starting")} · ${snapshot().codecSummary}`
                            : view() === "receive"
                              ? snapshot().receiving
                                ? t("receive.playing")
                                : t("status.waiting_host")
                              : t("settings.subtitle")}
                        </Text>
                      </View>
                      <View class="mt-2 rounded-full bg-muted px-2 py-1">
                        <Text class="text-muted-foreground" style={type("caption")}>
                          {badgeText()}
                        </Text>
                      </View>
                    </View>
                    {mainContent}
                  </View>
                </Scroll>
              </View>
              <View
                class="flex-row border-t border-border bg-background"
                style={{ paddingBottom: "env(safe-area-inset-bottom)" }}
                role="tablist"
                accessibilityLabel={t("a11y.tabs")}
              >
                {compactTab("broadcast", t("nav.broadcast"))}
                {compactTab("receive", t("nav.receive"))}
                {compactTab("settings", t("nav.settings"))}
              </View>
            </View>
          }
        >
          <View class="flex-1">
            <TitleBar class="h-10 border-b border-border bg-background">
              <View class="flex-1 flex-row items-center gap-3 px-4">
                <Text class="text-foreground font-semibold" style={type("headline")}>
                  AudioLink
                </Text>
                <View class="h-4 w-px bg-border" />
                <Text class="text-muted-foreground" style={type("callout")}>
                  {view() === "broadcast"
                    ? t("nav.broadcast")
                    : view() === "receive"
                      ? t("nav.receive")
                      : t("nav.settings")}
                </Text>
                <View class="flex-1" />
                <Text class="text-muted-foreground tabular-nums" style={type("caption")}>
                  {snapshot().nodeIdShort ? `ID ${snapshot().nodeIdShort}` : badgeText()}
                </Text>
              </View>
            </TitleBar>
            <View class="flex-1 flex-row">
              <View class="w-[236px] gap-1 border-r border-border bg-background px-3 py-4">
                <Text class="px-3 text-muted-foreground" style={type("caption")}>
                  {t("node.local")}
                </Text>
                <Text
                  class="px-3 text-foreground font-semibold"
                  style={type("body")}
                >
                  {snapshot().nodeName || t("node.starting")}
                </Text>
                <Text class="px-3 text-muted-foreground" style={type("footnote")}>
                  {snapshot().lanAddr || snapshot().listenAddr || "—"}
                </Text>
                <Text class="px-3 pb-3 text-muted-foreground font-mono" style={type("footnote")}>
                  {snapshot().nodeIdShort ? `ID ${snapshot().nodeIdShort}` : badgeText()}
                </Text>
                {navButton("broadcast", t("nav.broadcast"))}
                {navButton("receive", t("nav.receive"))}
                {navButton("settings", t("nav.settings"))}
              </View>
              <Scroll class="flex-1">
                <View class="px-8 py-6">{mainContent}</View>
              </Scroll>
            </View>
          </View>
        </If>
      </View>
    </Window>
  );
}

mount(App);
