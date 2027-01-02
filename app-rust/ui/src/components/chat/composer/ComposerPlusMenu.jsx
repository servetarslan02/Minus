import { Paperclip, Globe, Video } from "lucide-react";

// Dosya ve kaynak ekleme menüsü.
export default function ComposerPlusMenu({ addYoutube, fileRef, inputRef, plusMenuOpen, setInput, setPlusMenuOpen }) {
  return (
    <>
      {plusMenuOpen && (
        <div
          data-testid="composer-plus-popover"
          className="absolute left-0 bottom-9 w-[256px] rounded-[12px] border border-[var(--border)] bg-[var(--bg-elevated)] py-1.5 shadow-[0_14px_36px_rgba(0,0,0,0.65)] z-50"
        >
          <button
            type="button"
            onClick={() => {
              setPlusMenuOpen(false);
              fileRef.current?.click();
            }}
            className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
          >
            <Paperclip className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
            <span>Dosya veya görsel ekle</span>
          </button>
          <button
            type="button"
            onClick={() => {
              setPlusMenuOpen(false);
              setInput((prev) =>
                prev.startsWith("@derin-arastirma ")
                  ? prev
                  : `@derin-arastirma ${prev}`
              );
              setTimeout(() => inputRef.current?.focus(), 30);
            }}
            className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
          >
            <Globe className="w-3.5 h-3.5 text-[#3b76f6]" />
            <span>Derin Araştırma</span>
          </button>
          <button
            type="button"
            onClick={() => {
              setPlusMenuOpen(false);
              addYoutube();
            }}
            className="w-full px-3 py-2 text-left text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center gap-2.5 cursor-pointer transition"
          >
            <Video className="w-3.5 h-3.5 text-[#f85149]" />
            <span>YouTube videosunun yazısını ekle</span>
          </button>
        </div>
      )}
    </>
  );
}
