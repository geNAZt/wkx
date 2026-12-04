import type { BusTelegram } from '../api/types';

export type ViewId = 'overview' | 'topology' | 'gas' | 'catalog' | 'diagnostics' | 'floorplans';

export type DrawerTab = 'monitor' | 'jobs';

export type ThemeMode = 'dark' | 'light';

export interface TimestampedTelegram {
  seqId: number;
  receivedAt: string;
  receivedAtMs: number;
  telegram: BusTelegram;
}
