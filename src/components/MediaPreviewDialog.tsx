import type { PreviewFrame } from "../lib/api";
import { duration } from "../lib/format";
import { Card, GhostButton } from "./ui";

export function MediaPreviewDialog({
  title,
  frames,
  onClose,
}: {
  title: string;
  frames: PreviewFrame[];
  onClose: () => void;
}) {
  return (
    <div
      className="fixed inset-0 z-30 flex items-center justify-center bg-black/80 p-6 backdrop-blur-sm"
      onClick={onClose}
      role="dialog"
      aria-modal="true"
      aria-label={`Preview of ${title}`}
    >
      <div onClick={(event) => event.stopPropagation()}>
        <Card className="max-h-[90vh] max-w-4xl overflow-auto p-5">
          <div className="flex items-center justify-between gap-4">
            <div className="min-w-0">
              <p className="text-xs text-muted">Drive preview</p>
              <h2 className="truncate text-lg font-semibold">{title}</h2>
            </div>
            <GhostButton size="sm" onClick={onClose}>Close</GhostButton>
          </div>
          <div className="mt-4 grid grid-cols-2 gap-3">
            {frames.map((frame) => (
              <figure key={frame.timestamp_ms}>
                <img
                  src={frame.data_url}
                  alt={`Preview at ${duration(frame.timestamp_ms)}`}
                  className="rounded-lg border border-line"
                />
                <figcaption className="mt-1 text-center font-mono text-[10px] text-muted">
                  {duration(frame.timestamp_ms)}
                </figcaption>
              </figure>
            ))}
          </div>
        </Card>
      </div>
    </div>
  );
}
