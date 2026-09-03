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
  return [...map.values()].sort((a, b) => {
    const d = a.dayLabel.localeCompare(b.dayLabel);
    if (d) return d;
    const r = a.roomName.localeCompare(b.roomName);
    if (r) return r;
    return a.sessionTitle.localeCompare(b.sessionTitle);
  });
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
