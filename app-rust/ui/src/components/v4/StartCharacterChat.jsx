import React, { useState } from "react";
import { MessageCircle } from "lucide-react";
import { apiOk } from "../../api.js";
import { requestOpenSession } from "../../hooks/session/useOpenSessionEvent.js";
import { Button } from "../common/ui.jsx";

/** Karakter kartıyla yeni bir sohbet açar; hazır karakteri önce kaydeder. */
export default function StartCharacterChat({ character, toast }) {
  const [busy, setBusy] = useState(false);
  const start = async () => {
    setBusy(true);
    try {
      const card = character.id ?? (await apiOk("/api/characters", { method: "POST", body: JSON.stringify(character) })).id;
      const { id } = await apiOk(`/api/characters/${encodeURIComponent(card)}/chat`, { method: "POST" });
      requestOpenSession(id);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Button size="sm" variant="accentSoft" disabled={busy} onClick={start} title={`${character.name} ile yeni sohbet aç`}>
      <MessageCircle className="w-4 h-4" /> Sohbet aç
    </Button>
  );
}
