/**
 * Client-side error and performance reports to `POST /v1/client-events`.
 * Fire-and-forget: nothing here throws, and a report that fails to send is dropped, never reported itself.
 * Nothing personal goes out: the route has its ids replaced, URLs lose their query strings, addresses are removed.
 */

export type ClientEventKind = "error" | "crash" | "hang" | "vital" | "api_error";
export type VitalName = "LCP" | "INP" | "CLS";

export interface ReportInput {
  kind: ClientEventKind;
  message: string;
  stack?: string;
  /** The API's X-Request-Id for the failed call, when there was one. */
  requestId?: string;
  /** Vitals only. */
  name?: VitalName;
  /** Vitals only: milliseconds for LCP and INP, unitless for CLS. */
  value?: number;
}

interface ClientEventBody {
  client: "web";
  kind: ClientEventKind;
  message: string;
  stack?: string;
  route?: string;
  app_version: string;
  os?: string;
  request_id?: string;
  name?: VitalName;
  value?: number;
}

export const APP_VERSION = process.env.NEXT_PUBLIC_APP_VERSION || "dev";
export const EVENTS_URL = process.env.NEXT_PUBLIC_API_HOST + "/v1/client-events";

const MAX_EVENTS_PER_LOAD = 10;
const DEDUPE_MS = 60_000;
const MAX_MESSAGE = 500;
const MAX_STACK = 4000;

let sent = 0;
const lastSent = new Map<string, number>();
const vitalsSent = new Set<string>();

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const NUMBER = /^\d+$/;
const LONG_HEX = /^[0-9a-f]{16,}$/i;
const ADDRESS = /@|%40/i;

/** A path with its ids replaced by `[id]` (UUIDs, numbers, long hex, addresses), and no query string or fragment. */
export function scrubRoute(path: string): string {
  const pathname = path.split(/[?#]/, 1)[0] ?? "";
  return pathname
    .split("/")
    .map((seg) => (UUID.test(seg) || NUMBER.test(seg) || LONG_HEX.test(seg) || ADDRESS.test(seg) ? "[id]" : seg))
    .join("/");
}

/** Free text made safe to send: query strings and fragments cut off URLs, email addresses removed, then truncated. */
export function scrubText(text: string, max: number): string {
  const clean = text
    .replace(/(https?:\/\/[^\s?#)]+)[?#][^\s)]*/g, "$1")
    .replace(/[\w.+-]+(@|%40)[\w-]+(\.[\w-]+)+/gi, "[email]");
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
}

/** A short family string from the user agent ("iOS Safari", "macOS Chrome"), not the user agent itself. */
export function osFamily(ua: string): string {
  const os = /iPhone|iPad|iPod/.test(ua) ? "iOS"
    : /Android/.test(ua) ? "Android"
      : /Mac OS X|Macintosh/.test(ua) ? "macOS"
        : /Windows/.test(ua) ? "Windows"
          : /Linux|CrOS/.test(ua) ? "Linux" : "Other";
  const browser = /Edg(e|A|iOS)?\//.test(ua) ? "Edge"
    : /Firefox|FxiOS/.test(ua) ? "Firefox"
      : /Chrome|CriOS|Chromium/.test(ua) ? "Chrome"
        : /Safari/.test(ua) ? "Safari" : "Other";
  return `${os} ${browser}`;
}

/** Whether this report may go out, counting it if so. Vitals go once per name; the rest share the cap and de-dupe. */
function admit(input: ReportInput, now: number): boolean {
  if (input.kind === "vital") {
    const name = input.name ?? input.message;
    if (vitalsSent.has(name)) return false;
    vitalsSent.add(name);
    return true;
  }
  if (sent >= MAX_EVENTS_PER_LOAD) return false;
  const key = `${input.kind}|${input.message}`;
  const last = lastSent.get(key);
  if (last !== undefined && now - last < DEDUPE_MS) return false;
  lastSent.set(key, now);
  sent += 1;
  return true;
}

/** Send one event. Returns at once; never throws; drops duplicates within a minute and anything past the cap. */
export function reportEvent(input: ReportInput): void {
  try {
    if (typeof window === "undefined" || typeof fetch !== "function") return;
    const message = scrubText(String(input.message ?? ""), MAX_MESSAGE);
    if (!message) return;
    if (!admit({...input, message}, Date.now())) return;

    const body: ClientEventBody = {
      client: "web",
      kind: input.kind,
      message,
      route: scrubRoute(window.location.pathname),
      app_version: APP_VERSION,
      os: osFamily(navigator.userAgent ?? ""),
    };
    if (input.stack) body.stack = scrubText(String(input.stack), MAX_STACK);
    if (input.requestId) body.request_id = input.requestId;
    if (input.name) body.name = input.name;
    if (typeof input.value === "number" && Number.isFinite(input.value)) body.value = input.value;

    // keepalive lets the request outlive the page (CLS and INP arrive as the page is hidden).
    void fetch(EVENTS_URL, {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify(body),
      keepalive: true,
    }).catch(() => {
      /* dropped: a failed report is never reported */
    });
  } catch {
    /* never throws */
  }
}

/** Report something caught (an Error or anything else thrown) as `kind`. */
export function reportError(kind: ClientEventKind, err: unknown, requestId?: string): void {
  try {
    const e = err instanceof Error ? err : null;
    const message = e ? `${e.name}: ${e.message}` : typeof err === "string" ? err : "Non-error value thrown";
    reportEvent({kind, message, stack: e?.stack, requestId});
  } catch {
    /* never throws */
  }
}
