const paths = {
  plus: "M12 5v14M5 12h14",
  play: "M7 5l12 7-12 7V5z",
  pause: "M8 5v14M16 5v14",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6",
  folder: "M3 6h6l2 2h10v11H3V6z",
  settings: "M4 6h10M18 6h2M4 12h2M10 12h10M4 18h10M18 18h2M16 4v4M8 10v4M16 16v4",
  search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4",
  close: "M6 6l12 12M18 6L6 18",
  stop: "M7 7h10v10H7V7z",
  broom: "M14 4l6 6M17 7l-7 7M4 20c0-4 3-7 6-7l1 1c0 3-3 6-7 6z",
  redo: "M19 8a8 8 0 1 0 1 6M19 3v5h-5",
};
export type IconName = keyof typeof paths;

export const Icon = ({ name }: { name: IconName }) => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={paths[name]} />
  </svg>
);
