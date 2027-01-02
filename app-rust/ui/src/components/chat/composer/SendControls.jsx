import { SendButton } from './SendButtons.jsx';
import { QueueButtons } from './SendButtons.jsx';
import { StopButton } from './SendButtons.jsx';

// Durdur, kuyruğa ekle ya da gönder düğmesi.
export function SendControls({
  streaming, input, attachUrl, attachedDocs, stopStream, queueMode, recordSentPrompt, sendMessage,
  enqueuePrompt, compacting, modelLoading,
}) {
  return (
    <>
      {streaming && !input.trim() && !attachUrl && attachedDocs.length === 0 ? (
        <StopButton key="stop-btn" stopStream={stopStream} />
      ) : queueMode ? (
        <QueueButtons
          key="queue-send-btn"
          input={input}
          attachUrl={attachUrl}
          attachedDocs={attachedDocs}
          recordSentPrompt={recordSentPrompt}
          sendMessage={sendMessage}
          enqueuePrompt={enqueuePrompt}
          compacting={compacting}
          modelLoading={modelLoading}
        />
      ) : (
        <SendButton
          key="send-btn"
          input={input}
          attachUrl={attachUrl}
          attachedDocs={attachedDocs}
          recordSentPrompt={recordSentPrompt}
          sendMessage={sendMessage}
        />
      )}
    </>
  );
}
