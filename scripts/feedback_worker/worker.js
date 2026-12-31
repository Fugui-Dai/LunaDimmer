/**
 * Luna Dimmer - Feedback Forwarding Worker (Cloudflare Workers + Resend -> QQ Email)
 *
 * Endpoints:
 *   GET  /health        -> { ok: true }
 *   POST /api/feedback  -> validates payload, rate-limits by IP, forwards email via Resend
 *
 * Required Secret (Cloudflare Dashboard -> Settings -> Variables and Secrets):
 *   RESEND_API_KEY      -> Resend API Key (re_...)
 *
 * Optional Variables:
 *   TO_EMAIL            -> defaults to 1115406747@qq.com
 *   FROM_EMAIL          -> defaults to "Luna Dimmer Feedback <onboarding@resend.dev>"
 *                          (Note: onboarding@resend.dev can only deliver to the email
 *                           address registered to your Resend account.)
 */

const MAX_BODY_BYTES = 16 * 1024;
const RATE_WINDOW_MS = 10 * 60 * 1000; // 10 minutes
const RATE_MAX_REQUESTS = 5;
const MAX_RATE_ENTRIES = 1024;
const POW_DIFFICULTY = 4; // SHA-256 leading hex zeros ("0000")
const POW_MAX_AGE_MS = 15 * 60 * 1000; // 15 minutes freshness
const DEDUP_WINDOW_MS = 10 * 60 * 1000; // 10 minutes duplicate guard
const DEFAULT_DAILY_LIMIT = 50; // per-isolate safety fuse

// Per-isolate lightweight anti-abuse stores
const rateBuckets = new Map();
const usedChallenges = new Map();
const recentContentHashes = new Map();
let dailyCounter = { day: "", count: 0 };

function corsHeaders(env) {
  return {
    "Access-Control-Allow-Origin": (env && env.ALLOWED_ORIGIN) || "*",
    "Access-Control-Allow-Methods": "POST, GET, OPTIONS",
    "Access-Control-Allow-Headers": "Content-Type, User-Agent",
  };
}

function jsonResponse(data, status, env) {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
      ...corsHeaders(env),
    },
  });
}

function escapeHtml(str) {
  return String(str || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function stripTags(str, maxLen) {
  return String(str || "")
    .replace(/<[^>]*>/g, "")
    .replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F]/g, "")
    .trim()
    .slice(0, maxLen);
}

function isValidEmail(str) {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(str) && str.length <= 160;
}

function checkRateLimit(ip) {
  const now = Date.now();
  if (rateBuckets.size > MAX_RATE_ENTRIES) {
    for (const [k, list] of rateBuckets) {
      const alive = list.filter((t) => now - t < RATE_WINDOW_MS);
      if (alive.length === 0) rateBuckets.delete(k);
      else rateBuckets.set(k, alive);
    }
  }
  const key = ip || "unknown";
  const alive = (rateBuckets.get(key) || []).filter((t) => now - t < RATE_WINDOW_MS);
  if (alive.length >= RATE_MAX_REQUESTS) {
    rateBuckets.set(key, alive);
    return false;
  }
  alive.push(now);
  rateBuckets.set(key, alive);
  return true;
}

async function sha256Hex(text) {
  const bytes = new TextEncoder().encode(String(text || ""));
  const buf = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(buf))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

function randomHex(byteLen) {
  const arr = new Uint8Array(byteLen);
  crypto.getRandomValues(arr);
  return Array.from(arr)
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

function pruneMapByTime(map, maxAgeMs, now) {
  if (map.size <= MAX_RATE_ENTRIES) return;
  for (const [k, ts] of map) {
    if (now - ts > maxAgeMs) map.delete(k);
  }
}

function checkDailyCap(env) {
  const limit = Number((env && env.DAILY_EMAIL_LIMIT) || DEFAULT_DAILY_LIMIT);
  const today = new Date().toISOString().slice(0, 10);
  if (dailyCounter.day !== today) {
    dailyCounter = { day: today, count: 0 };
  }
  return dailyCounter.count < limit;
}

async function verifyPowToken(pow) {
  if (!pow || typeof pow !== "object") return { ok: false, error: "missing_pow" };
  const challenge = stripTags(pow.challenge || "", 128);
  const nonce = stripTags(pow.nonce || "", 32);
  if (!challenge || !/^\d+$/.test(nonce)) return { ok: false, error: "invalid_pow" };

  // Extract timestamp from "<ts>.<hex>" or "local.<ts>.<hex>"
  const parts = challenge.split(".");
  const tsRaw = parts[0] === "local" ? parts[1] : parts[0];
  const tsSec = Number(tsRaw);
  const now = Date.now();
  if (!Number.isFinite(tsSec) || Math.abs(now - tsSec * 1000) > POW_MAX_AGE_MS) {
    return { ok: false, error: "pow_expired" };
  }

  pruneMapByTime(usedChallenges, POW_MAX_AGE_MS, now);
  if (usedChallenges.has(challenge)) {
    return { ok: false, error: "pow_replayed" };
  }

  const digest = await sha256Hex(`${challenge}:${nonce}`);
  if (!digest.startsWith("0".repeat(POW_DIFFICULTY))) {
    return { ok: false, error: "pow_failed" };
  }

  usedChallenges.set(challenge, now);
  return { ok: true };
}

function formatDiagnosticsText(diag) {
  if (!diag || typeof diag !== "object") return "(not attached)";
  const safe = {};
  for (const [k, v] of Object.entries(diag)) {
    const cleanKey = stripTags(k, 40);
    if (typeof v === "string") safe[cleanKey] = stripTags(v, 200);
    else if (typeof v === "number" || typeof v === "boolean" || v === null) safe[cleanKey] = v;
  }
  return JSON.stringify(safe, null, 2);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: corsHeaders(env) });
    }

    if (request.method === "GET" && (url.pathname === "/" || url.pathname === "/health")) {
      return jsonResponse({ ok: true, service: "lunadimmer-feedback" }, 200, env);
    }

    if (request.method === "GET" && url.pathname === "/api/challenge") {
      const challenge = `${Math.floor(Date.now() / 1000)}.${randomHex(8)}`;
      return jsonResponse({ ok: true, challenge, difficulty: POW_DIFFICULTY }, 200, env);
    }

    if (url.pathname !== "/api/feedback") {
      return jsonResponse({ ok: false, error: "not_found" }, 404, env);
    }

    if (request.method !== "POST") {
      return jsonResponse({ ok: false, error: "method_not_allowed" }, 405, env);
    }

    const ip = request.headers.get("CF-Connecting-IP") || "";
    if (!checkRateLimit(ip)) {
      return jsonResponse({ ok: false, error: "rate_limited" }, 429, env);
    }

    const contentLength = Number(request.headers.get("Content-Length") || 0);
    if (contentLength > MAX_BODY_BYTES) {
      return jsonResponse({ ok: false, error: "payload_too_large" }, 413, env);
    }

    let rawText = "";
    try {
      rawText = await request.text();
    } catch {
      return jsonResponse({ ok: false, error: "read_failed" }, 400, env);
    }

    if (rawText.length > MAX_BODY_BYTES) {
      return jsonResponse({ ok: false, error: "payload_too_large" }, 413, env);
    }

    let payload;
    try {
      payload = JSON.parse(rawText);
    } catch {
      return jsonResponse({ ok: false, error: "invalid_json" }, 400, env);
    }

    if (!payload || typeof payload !== "object") {
      return jsonResponse({ ok: false, error: "invalid_payload" }, 400, env);
    }

    const type = stripTags(payload.type || "Feedback", 80);
    const description = stripTags(payload.description || "", 2000);
    const contact = stripTags(payload.contact || "", 200);
    const diagnosticsText = formatDiagnosticsText(payload.diagnostics);

    if (description.length < 10) {
      return jsonResponse({ ok: false, error: "description_too_short" }, 400, env);
    }

    // Reject obvious spam runs (8+ identical repeated chars)
    if (/(.)\1{7,}/.test(description)) {
      return jsonResponse({ ok: false, error: "spam_detected" }, 400, env);
    }

    // Verify Turnstile-style SHA-256 Proof-of-Work token (anti-bot / anti-replay)
    const powResult = await verifyPowToken(payload.pow);
    if (!powResult.ok) {
      return jsonResponse({ ok: false, error: powResult.error }, 403, env);
    }

    // Block identical duplicate content inside the dedup window
    const nowMs = Date.now();
    pruneMapByTime(recentContentHashes, DEDUP_WINDOW_MS, nowMs);
    const contentHash = await sha256Hex(description.toLowerCase());
    const lastSeen = recentContentHashes.get(contentHash);
    if (lastSeen && nowMs - lastSeen < DEDUP_WINDOW_MS) {
      return jsonResponse({ ok: false, error: "duplicate_feedback" }, 429, env);
    }

    // Daily send fuse protects Resend quota & QQ inbox
    if (!checkDailyCap(env)) {
      return jsonResponse({ ok: false, error: "daily_limit_reached" }, 429, env);
    }

    if (!env || !env.RESEND_API_KEY) {
      return jsonResponse({ ok: false, error: "server_not_configured" }, 500, env);
    }

    const toEmail = env.TO_EMAIL || "1115406747@qq.com";
    const fromEmail = env.FROM_EMAIL || "Luna Dimmer Feedback <onboarding@resend.dev>";
    const subject = `[LunaDimmer Feedback] ${type}`;
    const timeStr = new Date().toISOString();

    const textBody = [
      `Type: ${type}`,
      `Contact: ${contact || "(none)"}`,
      `Time (UTC): ${timeStr}`,
      "",
      "Description:",
      description,
      "",
      "Diagnostics:",
      diagnosticsText,
    ].join("\n");

    const htmlBody = `
      <div style="font-family: -apple-system, 'Segoe UI', 'Microsoft YaHei', sans-serif; line-height: 1.6; color: #1e293b;">
        <h2 style="margin: 0 0 12px; color: #0f172a;">Luna Dimmer 用户反馈</h2>
        <p style="margin: 4px 0;"><strong>类型：</strong>${escapeHtml(type)}</p>
        <p style="margin: 4px 0;"><strong>联系方式：</strong>${escapeHtml(contact || "(未填写)")}</p>
        <p style="margin: 4px 0;"><strong>时间 (UTC)：</strong>${escapeHtml(timeStr)}</p>
        <hr style="border: none; border-top: 1px solid #e2e8f0; margin: 14px 0;" />
        <p style="margin: 0 0 6px;"><strong>问题描述：</strong></p>
        <pre style="white-space: pre-wrap; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 8px; padding: 12px; margin: 0 0 14px; font-family: inherit;">${escapeHtml(description)}</pre>
        <p style="margin: 0 0 6px;"><strong>诊断信息：</strong></p>
        <pre style="white-space: pre-wrap; background: #0f172a; color: #e2e8f0; border-radius: 8px; padding: 12px; margin: 0; font-size: 12px; font-family: Consolas, monospace;">${escapeHtml(diagnosticsText)}</pre>
      </div>
    `;

    const emailPayload = {
      from: fromEmail,
      to: [toEmail],
      subject,
      text: textBody,
      html: htmlBody,
    };
    if (isValidEmail(contact)) {
      emailPayload.reply_to = contact;
    }

    try {
      const resendResp = await fetch("https://api.resend.com/emails", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${env.RESEND_API_KEY}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify(emailPayload),
      });

      if (!resendResp.ok) {
        const errBody = await resendResp.text().catch(() => "");
        return jsonResponse(
          { ok: false, error: "email_send_failed", status: resendResp.status, detail: errBody.slice(0, 200) },
          502,
          env
        );
      }

      const data = await resendResp.json().catch(() => ({}));
      recentContentHashes.set(contentHash, nowMs);
      dailyCounter.count += 1;
      return jsonResponse({ ok: true, id: data.id || "" }, 200, env);
    } catch (err) {
      return jsonResponse(
        { ok: false, error: "upstream_error", detail: String(err).slice(0, 200) },
        502,
        env
      );
    }
  },
};
