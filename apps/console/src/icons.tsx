// The console's own line icons: 24 by 24, one stroke width, drawn for this project.
import type { ReactNode } from "react";

const shapes: Record<string, ReactNode> = {
  overview: <><rect x="3.5" y="3.5" width="7" height="9" rx="1.5" /><rect x="13.5" y="3.5" width="7" height="5" rx="1.5" /><rect x="13.5" y="11.5" width="7" height="9" rx="1.5" /><rect x="3.5" y="15.5" width="7" height="5" rx="1.5" /></>,
  monitor: <><rect x="3" y="4.5" width="18" height="12" rx="2" /><path d="M9 20h6M12 16.5V20" /></>,
  laptop: <><rect x="5" y="5" width="14" height="10" rx="1.5" /><path d="M2.5 18.5h19" /></>,
  windows: <><rect x="3.5" y="3.5" width="7.5" height="7.5" rx="1" /><rect x="13" y="3.5" width="7.5" height="7.5" rx="1" /><rect x="3.5" y="13" width="7.5" height="7.5" rx="1" /><rect x="13" y="13" width="7.5" height="7.5" rx="1" /></>,
  apple: <><path d="M12 6.8c-1.8-1-3.8-.5-5 .8-1.4 1.5-1.5 4.4-.5 7.2.9 2.5 2.4 4.7 4 4.7.8 0 1.2-.5 2.1-.5s1.2.5 2 .5c1.5 0 2.9-2 3.8-4.2-2.2-.9-2.8-3.8-1.2-5.5.4-.5 1-.9 1.6-1.1-1-1.3-2.5-2.1-4.1-2-1 0-1.9.4-2.7.1Z" /><path d="M13.8 3.2c-.8.7-1.4 1.8-1.3 2.9 1.1.1 2.2-.5 2.9-1.3.7-.8 1.2-1.8 1.1-2.8-1 .1-2 .5-2.7 1.2Z" /></>,
  linux: <><rect x="3.5" y="4.5" width="17" height="15" rx="2.5" /><path d="m8 10 3 2.5-3 2.5M13 15h3.5" /></>,
  layers: <><path d="M12 3.5 3.5 8l8.5 4.5L20.5 8 12 3.5Z" /><path d="m3.5 12 8.5 4.5 8.5-4.5M3.5 16l8.5 4.5 8.5-4.5" /></>,
  activity: <path d="M3 12h4l2.5-7 5 14 2.5-7h4" />,
  users: <><circle cx="9" cy="8.5" r="3.5" /><path d="M2.5 20c0-3.6 2.9-6 6.5-6s6.5 2.4 6.5 6M16 5.3a3.5 3.5 0 0 1 0 6.4M18.5 14.6c1.9.8 3 2.6 3 5.4" /></>,
  shield: <><path d="M12 3 4.5 6v5.5c0 4.6 3 8 7.5 9.5 4.5-1.5 7.5-4.9 7.5-9.5V6L12 3Z" /><path d="m9 12 2.2 2.2L15.2 10" /></>,
  clipboard: <><rect x="5" y="4.5" width="14" height="16.5" rx="2" /><path d="M9 4.5V3.5h6v1M9 10h6M9 14h6M9 17.5h3.5" /></>,
  settings: <><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></>,
  gear: <><path d="M10.3 3.5h3.4l.5 2.5 1.7 1 2.4-.9 1.7 3-1.9 1.6v2.6l1.9 1.6-1.7 3-2.4-.9-1.7 1-.5 2.5h-3.4L9.8 18l-1.7-1-2.4.9-1.7-3 1.9-1.6v-2.6L4 9.1l1.7-3 2.4.9 1.7-1 .5-2.5Z" /><circle cx="12" cy="12" r="2.7" /></>,
  globe: <><circle cx="12" cy="12" r="8.5" /><path d="M3.5 12h17M12 3.5c2.5 2.4 3.7 5.2 3.7 8.5s-1.2 6.1-3.7 8.5c-2.5-2.4-3.7-5.2-3.7-8.5s1.2-6.1 3.7-8.5Z" /></>,
  search: <><circle cx="11" cy="11" r="6.5" /><path d="m16 16 4.5 4.5" /></>,
  plus: <path d="M12 5v14M5 12h14" />,
  more: <><circle cx="6" cy="12" r="1.1" /><circle cx="12" cy="12" r="1.1" /><circle cx="18" cy="12" r="1.1" /></>,
  chevron: <path d="m9 6 6 6-6 6" />,
  down: <path d="m6 9 6 6 6-6" />,
  close: <path d="M6 6l12 12M18 6 6 18" />,
  check: <><circle cx="12" cy="12" r="8.5" /><path d="m8.5 12.2 2.4 2.4 4.6-5" /></>,
  alert: <><path d="M12 4 3 19.5h18L12 4Z" /><path d="M12 10v4.5M12 17.2v.1" /></>,
  clock: <><circle cx="12" cy="12" r="8.5" /><path d="M12 7.5V12l3 2" /></>,
  failed: <><circle cx="12" cy="12" r="8.5" /><path d="m9 9 6 6M15 9l-6 6" /></>,
  info: <><circle cx="12" cy="12" r="8.5" /><path d="M12 11v5.5M12 7.8v.1" /></>,
  copy: <><rect x="8.5" y="8.5" width="11" height="11" rx="2" /><path d="M5.5 15.5h-.500a1.5 1.5 0 0 1-1.5-1.5V5a1.5 1.5 0 0 1 1.5-1.5h9A1.5 1.5 0 0 1 15.5 5v.500" /></>,
  download: <path d="M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 19.5h14" />,
  logout: <path d="M14 4.5h3.5a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H14M10 8l-4 4 4 4M6 12h9" />,
  refresh: <path d="M19.5 12a7.5 7.5 0 1 1-2.3-5.4M19.5 4.5v4.2h-4.2" />,
  stop: <rect x="6" y="6" width="12" height="12" rx="2" />,
  edit: <path d="M4.5 19.5 5.3 16 16 5.3a1.8 1.8 0 0 1 2.6 0l.100.1a1.8 1.8 0 0 1 0 2.6L8 18.7l-3.5.800ZM14.3 7l2.7 2.7" />,
  folder: <path d="M3.5 7a1.5 1.5 0 0 1 1.5-1.5h4.5l2 2.5H19A1.5 1.5 0 0 1 20.5 9.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5V7Z" />,
  file: <path d="M6.5 3.5h7l4 4v11a2 2 0 0 1-2 2h-9a1.5 1.5 0 0 1-1.5-1.5V5a1.5 1.5 0 0 1 1.5-1.5ZM13 3.5V8h4.5" />,
  up: <path d="M12 19.5V5M6.5 10.5 12 5l5.5 5.5" />,
  link: <path d="M10 14a4 4 0 0 0 5.700 0l3-3A4 4 0 0 0 13 5.300l-1 1M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1" />,
  trash: <path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l.800 12a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4l.800-12M10 11v5.5M14 11v5.5" />,
  lock: <><rect x="5" y="10.5" width="14" height="10" rx="2" /><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" /></>,
  menu: <path d="M4 7h16M4 12h16M4 17h16" />,
  server: <><rect x="4" y="4" width="16" height="6.5" rx="1.5" /><rect x="4" y="13.5" width="16" height="6.5" rx="1.5" /><path d="M7.5 7.2v.1M7.5 16.7v.1" /></>,
  revoke: <><path d="M12 3 4.5 6v5.5c0 4.6 3 8 7.5 9.5 4.5-1.5 7.5-4.9 7.5-9.5V6L12 3Z" /><path d="m9.5 9.5 5 5M14.5 9.5l-5 5" /></>,
  volume: <><path d="M11 5.5 6.5 9H4a1 1 0 0 0-1 1v4a1 1 0 0 0 1 1h2.5L11 18.5V5.5Z" /><path d="M15 9.2a4 4 0 0 1 0 5.6M17.8 6.8a7.5 7.5 0 0 1 0 10.4" /></>,
  "volume-off": <><path d="M11 5.5 6.5 9H4a1 1 0 0 0-1 1v4a1 1 0 0 0 1 1h2.5L11 18.5V5.5Z" /><path d="m15.5 9.5 5 5M20.5 9.5l-5 5" /></>,
  fullscreen: <path d="M8.5 4.5H5.5a1 1 0 0 0-1 1v3M15.5 4.5h3a1 1 0 0 1 1 1v3M8.5 19.5H5.5a1 1 0 0 1-1-1v-3M15.5 19.5h3a1 1 0 0 0 1-1v-3" />,
  "exit-fullscreen": <path d="M4.5 8.5h3a1 1 0 0 0 1-1v-3M19.5 8.5h-3a1 1 0 0 1-1-1v-3M4.5 15.5h3a1 1 0 0 1 1 1v3M19.5 15.5h-3a1 1 0 0 0-1 1v3" />,
  "arrow-up-right": <path d="M7 17 17 7M9 7h8v8" />,
  sun: <><circle cx="12" cy="12" r="4" /><path d="M12 2.5v2.2M12 19.3v2.2M4.9 4.9l1.6 1.6M17.5 17.5l1.6 1.6M2.5 12h2.2M19.3 12h2.2M4.9 19.1l1.6-1.6M17.5 6.5l1.6-1.6" /></>,
  moon: <path d="M20 14.8A8.5 8.5 0 0 1 9.2 4a8.5 8.5 0 1 0 10.8 10.8Z" />,
};

export type IconName = keyof typeof shapes;

export function Icon({ name, size = 18 }: { name: string; size?: number }) {
  return (
    <svg className="icon" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
      {shapes[name]}
    </svg>
  );
}

/** The brand mark. The shape is the approved logo; it is never recoloured by state. */
export function Mark({ size = 28 }: { size?: number }) {
  return (
    <svg className="mark" width={size} height={size} viewBox="0 0 192 192" aria-hidden="true" focusable="false">
      <rect width="192" height="192" rx="42" fill="#171B22" />
      <g transform="translate(38 30)">
        <path d="M12 14H59C77 14 91 28 91 45S77 76 59 76H43V56H59C65 56 70 51 70 45S65 35 59 35H33V51C33 56 30 59 25 59H18C13 59 10 56 10 51V17Q10 14 12 14Z" fill="#9CA3AF" />
        <path d="M35 63H47V80H36C29 80 25 85 25 90S29 100 36 100H50Q55 100 55 105V112Q55 117 50 117H35C16 117 10 105 10 90S21 63 35 63ZM65 83H78L104 112Q107 117 101 117H86L61 89Q57 83 65 83Z" fill="#FFFFFF" />
        <rect x="39" y="55" width="20" height="20" rx="5" fill="#9CA3AF" />
      </g>
    </svg>
  );
}
