import { useEffect, useRef } from "react";
import { basicSetup } from "codemirror";
import { EditorState, Compartment } from "@codemirror/state";
import { EditorView, keymap, placeholder as placeholderExt } from "@codemirror/view";
import { indentWithTab } from "@codemirror/commands";
import { yaml } from "@codemirror/lang-yaml";
import { oneDark } from "@codemirror/theme-one-dark";

const darkQuery = typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;

const baseTheme = EditorView.theme({
  "&": { fontSize: "12.5px", maxHeight: "28rem" },
  ".cm-scroller": { fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace", overflow: "auto" },
  ".cm-content": { minHeight: "12rem" },
  "&.cm-focused": { outline: "none" },
});

/**
 * YAML editor with syntax highlighting (CodeMirror) for task playbooks.
 * Uncontrolled internally; `value` changes from outside (e.g. loading a
 * built-in playbook) replace the document.
 */
export function PlaybookEditor({
  value,
  onChange,
  readOnly = false,
  placeholder,
  ariaLabel = "Playbook",
}: {
  value: string;
  onChange: (v: string) => void;
  readOnly?: boolean;
  placeholder?: string;
  ariaLabel?: string;
}) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const theme = useRef(new Compartment());
  const ro = useRef(new Compartment());

  useEffect(() => {
    if (!host.current) return;
    const v = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: value,
        extensions: [
          basicSetup,
          keymap.of([indentWithTab]),
          yaml(),
          EditorState.tabSize.of(2),
          baseTheme,
          theme.current.of(darkQuery?.matches ? oneDark : []),
          ro.current.of([EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)]),
          placeholder ? placeholderExt(placeholder) : [],
          EditorView.contentAttributes.of({ "aria-label": ariaLabel }),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) onChangeRef.current(u.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = v;
    const onScheme = (e: MediaQueryListEvent) => v.dispatch({ effects: theme.current.reconfigure(e.matches ? oneDark : []) });
    darkQuery?.addEventListener("change", onScheme);
    return () => {
      darkQuery?.removeEventListener("change", onScheme);
      v.destroy();
      view.current = null;
    };
    // created once; value / readOnly changes are applied below
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // external value changes (load / reset) replace the document
  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== value) v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: value } });
  }, [value]);

  useEffect(() => {
    view.current?.dispatch({ effects: ro.current.reconfigure([EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)]) });
  }, [readOnly]);

  return <div ref={host} className="overflow-hidden rounded-md border border-zinc-300 dark:border-zinc-700" />;
}
