// Agent Hub Pi monitor
import { randomUUID } from "node:crypto";
import { mkdirSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

export default function monitor(pi: ExtensionAPI) {
  const inbox = join(homedir(), ".agent-hub", "session-monitor", "inbox");
  let turnId: string | undefined;
  let failed = false;
  let reply = "";
  let lastTime = 0;

  function emit(ctx: ExtensionContext, hookEventName: string, userPrompt?: string) {
    try {
      const sessionId = ctx.sessionManager.getSessionId();
      if (!sessionId || !turnId) return;
      const eventId = randomUUID();
      // Preserve event order even if message_end and agent_settled coincide.
      const occurredAt = lastTime = Math.max(Date.now(), lastTime + 1);
      const payload = {
        agent: "pi", eventId, sessionId, turnId, occurredAt, hookEventName,
        source: "terminal", cwd: ctx.cwd, userPrompt, assistantReply: reply || undefined,
      };
      mkdirSync(inbox, { recursive: true });
      const temp = join(inbox, `.${eventId}.tmp`);
      writeFileSync(temp, JSON.stringify(payload), { flag: "wx", mode: 0o600 });
      renameSync(temp, join(inbox, `${occurredAt}-${eventId}.json`));
    } catch {
      // A monitor failure must never interrupt Pi.
    }
  }

  pi.on("before_agent_start", (event, ctx) => {
    turnId = randomUUID();
    failed = false;
    reply = "";
    emit(ctx, "UserPromptSubmit", event.prompt);
  });

  pi.on("message_end", ({ message }, ctx) => {
    if (message.role !== "assistant") return;
    failed = message.stopReason === "error";
    reply = message.content.filter(block => block.type === "text")
      .map(block => block.text).join("\n").trim();
    if (reply) emit(ctx, "AssistantResponse");
  });

  // agent_end may be followed by an automatic retry.
  pi.on("agent_settled", (event, ctx) => {
    emit(ctx, event.aborted ? "Interrupted" : failed ? "StopFailure" : "Stop");
    turnId = undefined;
  });
}
