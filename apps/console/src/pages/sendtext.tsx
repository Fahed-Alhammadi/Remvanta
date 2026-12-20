import { useEffect, useState } from "react";
import { Button, Dialog, Field } from "../ui";

/** Text typed or pasted here is put on the remote computer's clipboard. */
export function SendText({ onClose, onSend }: { onClose: () => void; onSend: (text: string) => void }) {
  const [text, setText] = useState("");
  useEffect(() => {
    // Where the browser allows it, start with what is on this computer's clipboard.
    navigator.clipboard?.readText?.().then((t) => setText((now) => now || t), () => {});
  }, []);
  return (
    <Dialog title="Send text to that computer" onClose={onClose} onSubmit={() => { onSend(text); onClose(); }} footer={
      <><Button onClick={onClose}>Cancel</Button><Button variant="primary" type="submit" disabled={!text}>Send text</Button></>
    }>
      <Field label="Text" hint="It goes on that computer's clipboard. Paste it there with Ctrl+V.">
        <textarea className="input textarea" rows={6} value={text} onChange={(e) => setText(e.target.value)} maxLength={262144} data-autofocus />
      </Field>
    </Dialog>
  );
}
