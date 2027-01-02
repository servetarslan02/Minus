import React, { useEffect, useState } from "react";
import { Popover } from "radix-ui";
import { Check, ChevronDown, ChevronRight, CircleOff, Theater } from "lucide-react";
import { apiOk } from "../../../api.js";
import { STARTERS, nameTaken } from "../../../utils/features/characters.js";
import CharacterFace from "../../common/CharacterFace.jsx";

const Row = ({ face, name, hint, on, ...rest }) => (
  <button type="button" role="option" aria-selected={on} className="char-row" {...rest}>
    {face}
    <span><strong>{name}</strong><small>{hint}</small></span>
    {on && <Check className="w-4 h-4 shrink-0 text-[var(--live-text)]" aria-hidden="true" />}
  </button>
);

/** Mesaj kutusundaki karakter seçimi: kayıtlı karakterler, hazır olanlar ve karaktersiz sohbet. */
export default function CharacterPicker({ character, busy, started, onPick, onManage, toast }) {
  const [open, setOpen] = useState(false);
  const [list, setList] = useState(null);
  useEffect(() => {
    if (!open) return undefined;
    let here = true;
    apiOk("/api/characters")
      .then((r) => here && setList(r.characters || []))
      .catch((e) => {
        if (!here) return;
        setList((old) => old || []);
        toast?.(`Karakterler okunamadı: ${e.message}`, "err");
      });
    return () => {
      here = false;
    };
  }, [open, toast]);
  const choose = (card) => {
    setOpen(false);
    onPick(card);
  };
  const row = (c) => (
    <Row key={c.id ?? c.name} face={<CharacterFace character={c} size={40} />} name={c.name} hint={c.tags || c.system_prompt} on={character?.name === c.name} disabled={busy} onClick={() => choose(c)} />
  );
  const offers = STARTERS.filter((s) => !nameTaken(list || [], s.name));
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <button type="button" data-testid="composer-character-btn" title={character ? `Karakter: ${character.name}` : "Karakter seç"} aria-label={character ? `Karakter: ${character.name}` : "Karakter seç"} className="composer-pill min-w-[40px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]">
          {character ? <CharacterFace character={character} size={22} /> : <Theater className="w-4 h-4 shrink-0" aria-hidden="true" />}
          <span className="hidden @xl:block truncate max-w-[130px] leading-[18px]">{character?.name || "Karakter"}</span>
          <ChevronDown className="hidden @xl:block w-3.5 h-3.5 opacity-65 shrink-0" aria-hidden="true" />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content side="top" align="start" sideOffset={8} collisionPadding={10} aria-label="Karakter seç" className="char-pop">
          <header>
            <h3>Karakter</h3>
            <p>{started ? "Seçtiğin karakterle yeni bir sohbet açılır." : "Modelin bu sohbetteki rolünü ve konuşma tarzını belirler."}</p>
          </header>
          <div className="char-list" role="listbox" aria-label="Karakterler">
            <Row face={<CircleOff className="w-5 h-5 mx-2.5 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />} name="Karaktersiz" hint="Minus kendi üslubuyla yanıtlar" on={!character} disabled={busy} onClick={() => (character ? choose(null) : setOpen(false))} />
            {(list || []).map(row)}
            {list && offers.length > 0 && <h4>Hazır karakterler</h4>}
            {list && offers.map(row)}
          </div>
          <button type="button" className="char-manage" onClick={() => { setOpen(false); onManage(); }}>
            Karakter ekle ya da düzenle <ChevronRight className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
