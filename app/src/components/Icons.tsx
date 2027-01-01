import type { ReactNode, SVGProps } from 'react';

function Svg({ children, ...props }: SVGProps<SVGSVGElement> & { children: ReactNode }) {
  return (
    <svg
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...props}
    >
      {children}
    </svg>
  );
}

type IconProps = SVGProps<SVGSVGElement>;

// Ink doodles: the wobble is drawn into the paths, and lines overshoot like a quick pen sketch. See DESIGN.md.
const Doodle = (p: IconProps & { children: ReactNode }) => <Svg width="24" height="24" strokeWidth="1.9" {...p} />;

export const BackIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M15.3 4.6C12.6 7 9.9 9.3 7.7 12.1c2.4 2.3 5 4.5 7.9 7.2" />
  </Doodle>
);

export const HomeIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M1.5 12.9Q6.6 8.3 11.7 2.6 16.9 7.1 22.7 11.7" />
    <path d="M4.9 9.6Q4 15.5 5 21.4 12.2 20.3 20 21.1 19.2 15.7 19.5 8.7" />
    <path d="M9.6 20.9Q9 17 9.9 14.2 12.1 12.8 14 14.5 14.7 17.5 14.1 20.6" />
    <path d="M16.3 5.9l.2-3.3 2.6.3-.2 5" />
  </Doodle>
);
export const VersionsIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M12.9 1.9Q16.5 4.9 22.1 6.7 17 10.3 11.5 12.4 7.3 9.3 2 8 7.7 5.4 13.6 2.5" />
    <path d="M1.9 12.3Q7.7 14.6 11.8 17.2 16.8 14.3 22.3 11.3" />
    <path d="M2.5 16.7Q7.2 19.7 12.3 21.9 16.5 18.8 21.7 16.2" />
  </Doodle>
);
export const ToolsIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M5.3 9.3Q4.5 6.7 5.9 3.9 10.9 2.6 16.2 3.5 19.9 4.2 21.9 8 18.3 6.9 16 9 10.7 8.4 4.6 9.5" />
    <path d="M9.2 9.4Q9.7 15.7 8.5 21.5 10.7 22.5 13 21.3 12.6 15.3 13.3 8.9" />
  </Doodle>
);
export const ProjectsIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M2.9 20.5Q1.7 12.6 2.7 4.5 6 3.7 9.3 4.4L11.3 7.4Q16.3 6.5 21.7 7.3 22.5 13.6 21.2 20.3 12.3 21.3 2 19.7" />
    <path d="M6.3 12.4Q8.2 10.8 9.6 12.3 11.2 13.8 12.9 12.2 14.7 10.8 17.3 12.3" />
    <path d="M6.5 16.3q3.2-1 6.3-.1" />
  </Doodle>
);
export const DoctorIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M7.3 2.3L4.2 2.9Q2.5 10.7 5.8 12.7 9.2 14.3 12 11.9 14.5 8.9 12.7 2.7L9.9 2.1" />
    <path d="M8.7 13.3Q7.3 21.7 13.3 22 19.3 21.3 18.3 15.1" />
    <path d="M18.5 15.2Q14.7 14.9 15.2 11.8 16 8.8 19.1 9.3 22.2 10.2 21.5 13 20.5 15.7 17.7 15" />
  </Doodle>
);
export const SettingsIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M10.1 2.2L13.7 1.9 14.3 5 16.7 6 19.3 4.1 21.5 7 19.6 9.4 20.1 11.6 22.9 12.7 22 16.2 18.9 16.2 17.3 18.2 18.1 21.2 14.7 22.6 12.8 20 10.4 20.2 8.2 22.4 5.3 20.5 6.2 17.5 4.8 15.5 1.7 15.1 1.9 11.5 4.9 10.7 5.7 8.5 4 5.9 6.7 3.6 9.2 5.3 10.5 1.9" />
    <path d="M12.6 8.8Q8.7 8.7 8.8 12.3 9.2 15.6 12.4 15.5 15.8 15 15.5 11.8 14.8 8.9 11.7 9" />
  </Doodle>
);
export const DevIcon = (p: IconProps) => (
  <Doodle {...p}>
    <path d="M8.2 2.9Q11.9 2.2 15.9 2.7" />
    <path d="M9.8 2.8Q10.3 6.2 9.7 9.4 6.6 14.2 3.6 19.3 3.5 21.6 6 21.7 12.2 22.3 18.4 21.5 21.1 21.2 20.3 18.9 17.4 14.1 14.5 9.5 13.9 6.1 14.4 2.5" />
    <path d="M7 15.4q2.7-1.5 5.1-.1 2.4 1.3 5.1-.2" />
  </Doodle>
);
export const MinimizeIcon = (p: IconProps) => (
  <Svg width="12" height="12" strokeWidth="1.5" {...p}>
    <path d="M5 12h14" />
  </Svg>
);
export const MaximizeIcon = (p: IconProps) => (
  <Svg width="12" height="12" strokeWidth="1.5" {...p}>
    <rect x="5" y="5" width="14" height="14" rx="2" />
  </Svg>
);
export const CloseIcon = (p: IconProps) => (
  <Svg width="12" height="12" strokeWidth="1.5" {...p}>
    <path d="M6 6l12 12M18 6L6 18" />
  </Svg>
);

export function LogoMark({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 2.5l8.2 4.75v9.5L12 21.5l-8.2-4.75v-9.5L12 2.5z"
        stroke="#5BE38C"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path
        d="M9.5 16.5V8h3.2a2.2 2.2 0 0 1 0 4.4H9.5m3.2 0l2 4.1"
        stroke="#5BE38C"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
