// M2: typed client for the Android Kotlin host bridge (`nsh/host`).
// Envelope v4 on the original v1 channel names, mirrored by NshHostProtocol.kt.
// Failures, timeouts and version mismatches become BridgeError codes
// so the UI can show an explicit state instead of silently falling back.
import { host } from "nsh";

export const BRIDGE_API = 4;
export const METHOD_STATE = "audiolink.v1.state";
export const METHOD_COMMAND = "audiolink.v1.command";

/** Host call timeout (ms); host state polls are local and answer in < 10 ms. */
const CALL_TIMEOUT_MS = 4_000;

export const Commands = {
  serviceStart: "service.start",
  serviceStop: "service.stop",
  selectRole: "role.select",
  senderConnect: "sender.connect",
  senderMute: "sender.toggleMute",
  historyClear: "history.clear",
  setDeviceName: "settings.setDeviceName",
  captureSelect: "capture.select",
  peerDisconnect: "peer.disconnect",
  peerSetGain: "peer.setGain",
  peerToggleMute: "peer.toggleMute",
  settingsSetPeerJitterPriority: "settings.setPeerJitterPriority",
  updateCheck: "update.check",
  updateDownload: "update.download",
  updateInstall: "update.install",
  discoveryRefresh: "discovery.refresh",
} as const;

export interface ServiceState {
  running: boolean;
  sendMode: boolean;
  playing: boolean;
  lowLatency: boolean;
  performanceMode: number;
  sampleRate: number;
  channelCount: number;
  requestedBufferFrames: number;
  actualBufferFrames: number;
  trackUnderruns: number;
  sourceUnderruns: number;
  framesWritten: number;
  silenceFrames: number;
  framesDropped: number;
  writeErrors: number;
  lastWriteError: number;
  ringBufferedFrames: number;
  ringCapacityFrames: number;
  ringUnderruns: number;
  ringOverflowFrames: number;
  queuedFrames: number;
  queueTargetFrames: number;
  bufferCapacityFrames: number;
  lastError: string;
}

export interface EngineState {
  running: boolean;
  name: string;
  idShort: string;
  addr: string;
  canReceive: boolean;
  canSend: boolean;
  error: string;
}

export interface PeerState {
  idHex: string;
  idShort: string;
  name: string;
  addr: string;
  state: string;
  stateLabel: string;
  streaming: boolean;
  broadcasting: boolean;
  broadcastFailed: boolean;
  e2eLatencyUs: number;
  bitrateBps: number;
  lossPctX100: number;
  rttUs: number;
  bufferLevelUs: number;
  jitterP95Us: number;
  plcCount: number;
  lateDrops: number;
  localGainPermille: number;
  negotiatedFrameMs: number;
  jitterMaxMs: number;
  jitterPriority: "latency" | "stability";
}

export interface CaptureState {
  loopbackSupported: boolean;
  projectionDenied: boolean;
  selection: "off" | "microphone" | "systemLoopback";
  state: "Idle" | "AwaitingPermission" | "Starting" | "Running" | "Stopping" | "Failed";
  attempts: number;
  note: string;
  ringOverflowFrames: number;
  ringAvailableFrames: number;
}

export interface SenderState {
  targetAddr: string;
  connecting: boolean;
  sending: boolean;
  muted: boolean;
  receiveRequest: boolean;
  connectFailure: string;
  error: string;
}

export interface TelemetryState {
  available: boolean;
  peers?: number;
  streamId?: number;
  rttUs?: number;
  jitterUs?: number;
  jitterP95Us?: number;
  lossPctX100?: number;
  bitrateBps?: number;
  frameMs?: number;
  channels?: number;
  bufferLevelUs?: number;
  underruns?: number;
  plcCount?: number;
  lateDrops?: number;
  e2eLatencyUs?: number;
}

export interface DiscoveredHost {
  id: string;
  name: string;
  addr: string;
  compatible: boolean;
}

export interface DiscoveryState {
  hosts: DiscoveredHost[];
  failed: boolean;
  scanning: boolean;
}

export interface RecentHost {
  id: string;
  name: string;
  addr: string;
  lastConnectedAt: number;
}

export interface UpdateState {
  state:
    | "idle"
    | "checking"
    | "upToDate"
    | "available"
    | "downloading"
    | "ready"
    | "needsPermission"
    | "failed";
  currentVersion: string;
  version: string;
  percent: number;
  message: string;
  notes: string;
  publishedAt: string;
}

export interface HostSnapshot {
  api: number;
  host: { platform: string; versionName: string; debug: boolean; shell: string; deviceName: string };
  history: RecentHost[];
  service: ServiceState;
  engine: EngineState;
  peers: PeerState[];
  peersNote: string;
  capture: CaptureState;
  sender: SenderState;
  telemetry: TelemetryState;
  discovery: DiscoveryState;
  update: UpdateState;
  hostNotice: { code: string; message: string };
}

export class BridgeError extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(message);
    this.name = "BridgeError";
    this.code = code;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function classifyCallError(error: unknown): BridgeError {
  const code = isRecord(error) && typeof error.code === "string" ? error.code : "";
  const message = error instanceof Error ? error.message : String(error);
  switch (code) {
    case "ETIMEDOUT":
      return new BridgeError("E_TIMEOUT", message);
    case "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM":
      return new BridgeError("E_UNAVAILABLE", message);
    case "ERR_ACCESS_DENIED":
      return new BridgeError("E_DENIED", message);
    default:
      return new BridgeError("E_HOST", message);
  }
}

function checkApi(record: Record<string, unknown>): void {
  if (typeof record.api !== "number" || record.api !== BRIDGE_API) {
    throw new BridgeError(
      "E_API_VERSION",
      `host bridge api ${String(record.api)} does not match expected ${BRIDGE_API}`,
    );
  }
}

function envelopeError(record: Record<string, unknown>): BridgeError {
  const body = isRecord(record.error) ? record.error : {};
  const code = typeof body.code === "string" ? body.code : "E_HOST";
  const message = typeof body.message === "string" ? body.message : "host call failed";
  return new BridgeError(code, message);
}

async function callHost(name: string, args: unknown): Promise<Record<string, unknown>> {
  let response: unknown;
  try {
    response = await host.call(name, args, { timeout: CALL_TIMEOUT_MS });
  } catch (error) {
    throw classifyCallError(error);
  }
  if (!isRecord(response)) {
    throw new BridgeError("E_HOST", "host returned a non-object response");
  }
  return response;
}

// Older Windows hosts included the app name in both discovery and the handshake.
function displayHost<T extends { name: string }>(host: T): T {
  const name = host.name.replace(/^AudioLink · /, "").trim();
  return name && name !== host.name ? { ...host, name } : host;
}

export async function fetchState(): Promise<HostSnapshot> {
  const record = await callHost(METHOD_STATE, { api: BRIDGE_API });
  checkApi(record);
  if (record.ok !== true) throw envelopeError(record);
  const state = record.state;
  if (!isRecord(state)) {
    throw new BridgeError("E_HOST", "host state response is missing state");
  }
  checkApi(state);
  const snapshot = state as unknown as HostSnapshot;
  return {
    ...snapshot,
    peers: snapshot.peers.map(displayHost),
    history: snapshot.history.map(displayHost),
    discovery: { ...snapshot.discovery, hosts: snapshot.discovery.hosts.map(displayHost) },
  };
}

export async function sendCommand(
  cmd: string,
  args: Record<string, unknown> = {},
): Promise<void> {
  const record = await callHost(METHOD_COMMAND, { api: BRIDGE_API, cmd, ...args });
  checkApi(record);
  if (record.ok !== true) throw envelopeError(record);
}

export function toBridgeError(error: unknown): BridgeError {
  if (error instanceof BridgeError) return error;
  const message = error instanceof Error ? error.message : String(error);
  return new BridgeError("E_HOST", message);
}
