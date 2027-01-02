import LiveErrorBanner from "../status/LiveErrorBanner.jsx";
import StrataUpdateCorner from "../status/StrataUpdateCorner.jsx";
import ChatTopBar from "./topbar/ChatTopBar.jsx";
import ChatWelcome from "./messages/ChatWelcome.jsx";
import CharacterIntro from "./messages/CharacterIntro.jsx";
import ChatMessageList from "./messages/ChatMessageList.jsx";
import ChatOutline from "./outline/ChatOutline.jsx";
import ChatComposer from "./composer/ChatComposer.jsx";
import OverviewPanel from "./context/OverviewPanel.jsx";
import { SIDEBAR_PX } from "../../utils/app/floatingDockLayout.js";

// Orta alan: üst çubuk, sohbet akışı, mesaj kutusu ve sağ sütun.
export default function ChatStage({
  ctx,
  layout,
  attachAnyFile,
  setDragOver,
  setInput,
  toast,
  inputRef,
  messages,
  viewportW,
  sbOpen,
  overviewOpen,
  rightDrawerOpen,
  strataUpdate,
  strataUp,
  cloudActive,
  quickSvc,
  scrollRef,
  chatContentRef,
  character,
  theme,
  sessionId,
  todos,
  streaming,
  fileSummary,
  latestCheckpoint,
  resumeRun,
  openReviewPanel,
  clearAllTodos,
  onAcceptOrDismissDiff,
}) {
  return (
    <main
      onDragOver={(e) => {
        if (Array.from(e.dataTransfer?.types || []).includes("Files")) {
          e.preventDefault();
          setDragOver(true);
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) {
          setDragOver(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDragOver(false);
        const files = Array.from(e.dataTransfer?.files || []);
        for (const f of files) attachAnyFile(f);
      }}
      className={`flex-1 flex-col min-w-0 h-dvh relative ${layout.chatVisible ? "flex" : "hidden"}`}
    >
      <ChatTopBar ctx={ctx} />
      <LiveErrorBanner
        onSendErrorToAgent={(report) => {
          setInput(report);
          toast("Hata mesaj kutusuna yazıldı, Enter ile gönderebilirsin.");
          setTimeout(() => inputRef.current?.focus(), 40);
        }}
      />
      {(() => {
        const home = messages.length === 0;
        const canvasW = viewportW - (sbOpen ? SIDEBAR_PX : 8) - 10;
        const overviewVisible = overviewOpen && !rightDrawerOpen && canvasW >= 760;
        // Açık güncelleme kartı mesaj kutusunun sağındaki sütuna girer, sohbet sola kayar; genel bakış da aynı sütundadır.
        const cardInColumn = strataUpdate.wanted && !strataUpdate.mini && !rightDrawerOpen && canvasW >= 900;
        const sideColumn = overviewVisible || cardInColumn;
        const updateCorner = (place) => (
          <StrataUpdateCorner place={place} tight={!sideColumn && !strataUpdate.mini} strata={strataUpdate} modelUp={strataUp} cloud={cloudActive} onStartModel={() => quickSvc("strata", "start")} />
        );
        return (
          <>
            <div className={`@container flex-1 min-h-0 flex relative bg-[var(--bg-canvas)] rounded-[14px] border border-[var(--border-subtle)] mb-2 mr-2 ${sbOpen ? "" : "ml-2"} overflow-hidden`}>
              {/* Sol/Orta Sohbet Akışı + Mesaj Kutusu */}
              <div className="@container flex-1 min-w-0 flex flex-col relative">
                <ChatOutline messages={messages} scrollRef={scrollRef} hidden={rightDrawerOpen} />
                {/* ================= CHAT STREAM ================= */}
                {!home && <div className="chat-fade" aria-hidden="true" />}
                <div
                  ref={scrollRef}
                  data-home={home || undefined}
                  className={`flex-1 overflow-y-auto [scrollbar-gutter:stable] px-4 ${home ? "@2xl:px-6 py-6" : "@2xl:pl-11 @2xl:pr-6 pt-5 pb-10"}`}
                >
                  <div
                    ref={chatContentRef}
                    className="chat-col flex flex-col gap-5 min-h-full"
                  >
                    <CharacterIntro character={character} empty={messages.length === 0}>
                      {messages.length === 0 ? <ChatWelcome ctx={ctx} /> : <ChatMessageList ctx={ctx} />}
                    </CharacterIntro>
                  </div>
                </div>
                {/* ================= COMPOSER (Antigravity Command Surface) ================= */}
                <ChatComposer
                  ctx={ctx}
                  padClassName={home ? "px-4 @2xl:px-6" : "px-4 @2xl:pl-11 @2xl:pr-6 chat-gutter"}
                  corner={sideColumn ? null : updateCorner("dock")}
                />
              </div>

              {/* Sağ sütun: genel bakış ve güncelleme kartı. Sohbetin üstüne binmez, başka sağ panel açılınca gizlenir. */}
              {sideColumn && (
                <div className="overview-col">
                  {overviewVisible && <OverviewPanel
                    hidden={rightDrawerOpen}
                    theme={theme}
                    sessionId={sessionId}
                    messages={messages}
                    todos={todos}
                    streaming={streaming}
                    fileSummary={fileSummary}
                    latestCheckpoint={latestCheckpoint}
                    onResume={resumeRun}
                    onOpenReview={(focusPath = null) => openReviewPanel(focusPath)}
                    onClearTodos={clearAllTodos}
                    onAcceptAllChanges={onAcceptOrDismissDiff}
                    toast={toast}
                  />}
                  {updateCorner("side")}
                </div>
              )}
            </div>
          </>
        );
      })()}
    </main>
  );
}
