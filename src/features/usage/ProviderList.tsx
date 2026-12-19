import { useRef, useState, type ReactNode } from "react";
import { Reorder } from "motion/react";
import { Check, DotsSixVertical, PencilSimple } from "../../ui/iconset";
import { springs } from "../../design/motion";
import { TextField } from "../../ui/controls";
import { t } from "../../i18n";

export interface ProviderListItem {
  id: string;
  name: string;
  renameInitial: string;
  placeholder: string;
  hint?: ReactNode;
  icon: ReactNode;
  dim?: boolean;
  trailing: ReactNode;
}

/**
 * Drag-to-reorder (or Alt+Up/Down) provider list with inline renaming, shared by built-in and custom providers.
 */
export function ProviderList({
  items,
  onReorder,
  onMove,
  onRename,
}: {
  items: ProviderListItem[];
  onReorder: (ids: string[]) => void;
  onMove: (id: string, by: number) => void;
  onRename: (id: string, name: string) => void;
}) {
  const [dragging, setDragging] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  // While dragging, the order lives here and is saved once on drop, not on every step.
  const [moving, setMovingState] = useState<string[] | null>(null);
  const movingRef = useRef<string[] | null>(null);
  const setMoving = (next: string[] | null) => setMovingState((movingRef.current = next));

  const shown = (() => {
    if (!moving) return items;
    const byId = new Map(items.map((item) => [item.id, item]));
    const ordered: ProviderListItem[] = [];
    for (const id of moving) {
      const item = byId.get(id);
      if (!item) continue;
      ordered.push(item);
      byId.delete(id);
    }
    return [...ordered, ...byId.values()];
  })();

  const commit = () => {
    if (!renaming) return;
    onRename(renaming, draft);
    setRenaming(null);
  };

  return (
    <Reorder.Group as="div" axis="y" values={shown.map((item) => item.id)} onReorder={setMoving} className="divide-y divide-separator">
      {shown.map((item) => (
        <Reorder.Item
          key={item.id}
          value={item.id}
          as="div"
          transition={springs.snappy}
          onDragStart={() => setDragging(item.id)}
          onDragEnd={() => {
            setDragging(null);
            if (movingRef.current) onReorder(movingRef.current);
            setMoving(null);
          }}
          whileDrag={{ scale: 1.02 }}
          // Alt+Up / Alt+Down on the row, or on any control in it, moves the card one place.
          tabIndex={0}
          aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
          onKeyDown={(e) => {
            if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
            e.preventDefault();
            onMove(item.id, e.key === "ArrowUp" ? -1 : 1);
          }}
          className={`group relative flex min-h-11 cursor-grab items-center gap-2.5 px-3 py-1.5 outline-none focus-visible:bg-fill-2 active:cursor-grabbing ${
            dragging === item.id ? "z-10 rounded-[10px] bg-elevated shadow-[0_6px_18px_rgb(0_0_0/0.45)] material:shadow-level4 m3-dragged" : ""
          }`}
        >
          <span title={t("Drag or Alt+Up/Down to reorder")} className="-ms-1 shrink-0">
            <DotsSixVertical size={13} weight="bold" className="text-label-4 transition-colors group-hover:text-label-3" />
          </span>
          {item.icon}
          <div className="min-w-0 flex-1 select-none">
            {renaming === item.id ? (
              <div
                onPointerDown={(e) => e.stopPropagation()}
                onKeyDown={(e) => {
                  // Inside the field: Escape keeps the old name, Alt+arrows do not move the card.
                  e.stopPropagation();
                  if (e.key === "Escape") setRenaming(null);
                }}
              >
                <TextField autoFocus value={draft} onChange={setDraft} onSubmit={commit} placeholder={item.placeholder} width="w-40" />
              </div>
            ) : (
              <div className={`truncate text-body ${item.dim ? "text-label-3" : "text-label"}`}>{item.name}</div>
            )}
            {item.hint && <div className="truncate text-caption text-label-3">{item.hint}</div>}
          </div>
          <div className="flex items-center gap-2" onPointerDown={(e) => e.stopPropagation()}>
            <button
              aria-label={renaming === item.id ? t("Save") : t("Rename")}
              title={renaming === item.id ? t("Save") : t("Rename")}
              onClick={() => {
                if (renaming === item.id) return commit();
                setDraft(item.renameInitial);
                setRenaming(item.id);
              }}
              className={`pressable flex size-6 items-center justify-center rounded-full text-label-3 hover:text-label-2 ${renaming === item.id ? "" : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100"}`}
            >
              {renaming === item.id ? <Check size={12} weight="bold" /> : <PencilSimple size={12} weight="bold" />}
            </button>
            {item.trailing}
          </div>
        </Reorder.Item>
      ))}
    </Reorder.Group>
  );
}
