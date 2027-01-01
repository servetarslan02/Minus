import React, { useState } from "react";
import { MessageCircle } from "lucide-react";
import { apiOk } from "../../api.js";
import { requestOpenSession } from "../../hooks/useOpenSessionEvent.js";
import { Button } from "../ui.jsx";

/** Karakter kartıyla yeni bir sohbet açar. */
export default function StartCharacterChat({ character, toast }) {
  const [busy, setBusy] = useState(false);
  const start = async () => {
    setBusy(true);
    try {
      const { id } = await apiOk(`/api/characters/${encodeURIComponent(character.id)}/chat`, { method: "POST" });
      requestOpenSession(id);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Button size="xs" variant="accentSoft" disabled={busy} onClick={start} title={`${character.name} ile yeni sohbet aç`}>
      <MessageCircle className="w-3.5 h-3.5" /> Sohbet Aç
    </Button>
  );
}
