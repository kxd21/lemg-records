import type { RecordingDetail } from "./api";

export type RecordingGroup = {
  key: string;
  dayLabel: string;
  roomName: string;
  sessionTitle: string;
  recordings: RecordingDetail[];
};

export function groupRecordings(recordings: RecordingDetail[]): RecordingGroup[] {
  const map = new Map<string, RecordingGroup>();
  for (const r of recordings) {
    const dayLabel = dayHeading(r.day_date, r.session_title);
    const roomName = r.room_name?.trim() || "Unassigned room";
    const sessionTitle = r.session_title?.trim() || ungroupedTitle(r);
    const key = `${r.day_date || ""}|${roomName}|${sessionTitle}`;
    let group = map.get(key);
    if (!group) {
      group = { key, dayLabel, roomName, sessionTitle, recordings: [] };
      map.set(key, group);
    }
    group.recordings.push(r);
  }
  for (const group of map.values()) {
    group.recordings.sort((a, b) => {
      const aTime = recordingTime(a.recorded_at);
      const bTime = recordingTime(b.recorded_at);
      if (aTime !== bTime) return aTime - bTime;
      return a.original_filename.localeCompare(b.original_filename, undefined, { numeric: true });
    });
  }
  return [...map.values()].sort((a, b) => {
    const d = a.dayLabel.localeCompare(b.dayLabel);
    if (d) return d;
    const r = a.roomName.localeCompare(b.roomName);
    if (r) return r;
    return a.sessionTitle.localeCompare(b.sessionTitle);
  });
}

function recordingTime(value: string | null | undefined): number {
  if (!value) return Number.MAX_SAFE_INTEGER;
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? Number.MAX_SAFE_INTEGER : parsed;
}

function dayHeading(dayDate: string | null | undefined, sessionTitle: string | null | undefined): string {
  if (dayDate) return `Day · ${dayDate}`;
  if (sessionTitle) return "Show days";
  return "Ungrouped";
}

function ungroupedTitle(r: RecordingDetail): string {
  const rel = r.relative_path || "";
  const top = rel.split(/[/\\]/).find(Boolean);
  return top || "Ungrouped files";
}
