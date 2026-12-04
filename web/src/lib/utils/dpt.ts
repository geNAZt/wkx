function hexToBytes(hex: string): number[] {
  const clean = hex.replace(/[^0-9a-fA-F]/g, '');
  if (clean.length === 0 || clean.length % 2 !== 0) return [];
  const bytes: number[] = [];
  for (let i = 0; i < clean.length; i += 2) {
    bytes.push(Number.parseInt(clean.slice(i, i + 2), 16));
  }
  return bytes;
}

function parseDpt(dpt?: string | null): { main: number; sub: number | null } | null {
  if (!dpt) return null;
  const trimmed = dpt.trim();
  const dpstMatch = /^DPST-(\d+)-(\d+)$/i.exec(trimmed);
  if (dpstMatch) {
    return {
      main: Number.parseInt(dpstMatch[1], 10),
      sub: Number.parseInt(dpstMatch[2], 10),
    };
  }
  const dptMatch = /^DPT-(\d+)$/i.exec(trimmed);
  if (dptMatch) {
    return { main: Number.parseInt(dptMatch[1], 10), sub: null };
  }
  const dottedMatch = /^(\d+)\.(\d+)$/.exec(trimmed);
  if (dottedMatch) {
    return {
      main: Number.parseInt(dottedMatch[1], 10),
      sub: Number.parseInt(dottedMatch[2], 10),
    };
  }
  const plain = /^(\d+)$/.exec(trimmed);
  if (plain) {
    return { main: Number.parseInt(plain[1], 10), sub: null };
  }
  return null;
}

function decodeDpt1(bit: number, sub: number | null): string {
  const on = (bit & 1) === 1;
  switch (sub) {
    case 2:
      return on ? 'True' : 'False';
    case 3:
      return on ? 'Enable' : 'Disable';
    case 8:
      return on ? 'Down' : 'Up';
    case 9:
    case 19:
      return on ? 'Open' : 'Closed';
    case 10:
      return on ? 'Start' : 'Stop';
    case 11:
      return on ? 'Active' : 'Inactive';
    case 18:
      return on ? 'Occupied' : 'Not occupied';
    default:
      return on ? 'On' : 'Off';
  }
}

function decodeDpt9(b0: number, b1: number): number {
  const raw = (b0 << 8) | b1;
  const sign = (raw & 0x8000) !== 0;
  const exponent = (raw >> 11) & 0x0f;
  let mantissa = raw & 0x07ff;
  if (sign) {
    mantissa -= 2048;
  }
  return 0.01 * mantissa * (1 << exponent);
}

function formatFloat(val: number): string {
  const rounded = Math.round(val * 100) / 100;
  return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(2).replace(/0$/, '');
}

function dpt9Unit(sub: number | null): string {
  switch (sub) {
    case 1:
    case 2:
    case 3:
      return ' °C';
    case 4:
      return ' lx';
    case 5:
      return ' m/s';
    case 6:
      return ' Pa';
    case 7:
      return ' %';
    case 8:
      return ' ppm';
    case 20:
      return ' mV';
    case 21:
      return ' mA';
    case 24:
      return ' kW';
    default:
      return '';
  }
}

export function formatDptValue(
  payloadHex: string,
  dpt?: string | null,
  objectSize?: string | null,
): string {
  const bytes = hexToBytes(payloadHex);
  if (bytes.length === 0) return '—';

  const parsed = parseDpt(dpt);
  const main = parsed?.main ?? null;
  const sub = parsed?.sub ?? null;

  if (main === 1 || (!main && objectSize === '1 Bit' && bytes.length === 1 && bytes[0] <= 1)) {
    return decodeDpt1(bytes[0], sub);
  }

  if (main === 5 && bytes.length >= 1) {
    if (sub === 1) return `${Math.round((bytes[0] / 255) * 100)} %`;
    if (sub === 3) return `${Math.round((bytes[0] / 255) * 360)} °`;
    if (sub === 4) return `${bytes[0]} %`;
    return String(bytes[0]);
  }

  if (main === 6 && bytes.length >= 1) {
    const signed = bytes[0] > 127 ? bytes[0] - 256 : bytes[0];
    return String(signed);
  }

  if (main === 7 && bytes.length >= 2) {
    const u16 = (bytes[0] << 8) | bytes[1];
    if (sub === 2) return `${u16} ms`;
    if (sub === 5) return `${u16} s`;
    if (sub === 6) return `${u16} min`;
    if (sub === 7) return `${u16} h`;
    return String(u16);
  }

  if (main === 8 && bytes.length >= 2) {
    const raw = (bytes[0] << 8) | bytes[1];
    const i16 = raw >= 0x8000 ? raw - 0x10000 : raw;
    return String(i16);
  }

  if (main === 9 && bytes.length >= 2) {
    return `${formatFloat(decodeDpt9(bytes[0], bytes[1]))}${dpt9Unit(sub)}`;
  }

  if ((main === 12 || main === 13 || main === 14) && bytes.length >= 4) {
    const view = new DataView(new Uint8Array(bytes.slice(0, 4)).buffer);
    if (main === 12) return String(view.getUint32(0, false));
    if (main === 13) return String(view.getInt32(0, false));
    return formatFloat(view.getFloat32(0, false));
  }

  if (main === 16) {
    const chars = bytes.filter((b) => b !== 0).map((b) => String.fromCharCode(b));
    return chars.join('') || '""';
  }

  if ((main === 17 || main === 18) && bytes.length >= 1) {
    return `Scene ${(bytes[0] & 0x3f) + 1}`;
  }

  return `0x${bytes.map((b) => b.toString(16).toUpperCase().padStart(2, '0')).join(' ')}`;
}

export interface EncodedDptPayload {
  payload_hex: string;
  is_short: boolean;
}

export function isBooleanDpt(dpt?: string | null, objectSize?: string | null): boolean {
  const parsed = parseDpt(dpt);
  if (parsed) return parsed.main === 1;
  return objectSize === '1 Bit';
}

function bytesToHex(bytes: number[]): string {
  return bytes.map((b) => (b & 0xff).toString(16).toUpperCase().padStart(2, '0')).join('');
}

function encodeDpt9(val: number): number[] {
  if (!Number.isFinite(val)) {
    throw new Error('Invalid floating-point number');
  }
  if (val === 0) return [0x00, 0x00];
  let exp = 0;
  let mantissa = Math.round(val * 100);
  while ((mantissa < -2048 || mantissa > 2047) && exp < 15) {
    exp += 1;
    mantissa = Math.round((val * 100) / (1 << exp));
  }
  mantissa = Math.max(-2048, Math.min(2047, mantissa));
  const sign = mantissa < 0 ? 1 : 0;
  const raw = (sign << 15) | ((exp & 0x0f) << 11) | (mantissa & 0x07ff);
  return [(raw >> 8) & 0xff, raw & 0xff];
}

export function encodeDptValue(
  input: string,
  dpt?: string | null,
  objectSize?: string | null,
): EncodedDptPayload {
  const trimmed = input.trim();
  if (!trimmed) {
    throw new Error('Enter a value to send.');
  }

  // Raw hex escape hatch: 0x01, 0x0C1A, etc.
  if (/^0x/i.test(trimmed)) {
    const clean = trimmed.slice(2).replace(/\s+/g, '');
    if (!clean || clean.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(clean)) {
      throw new Error('Invalid hex payload (expected even number of hex digits after 0x).');
    }
    const bytes = hexToBytes(clean);
    const shortHint = isBooleanDpt(dpt, objectSize) && bytes.length === 1 && bytes[0] <= 0x3f;
    return { payload_hex: clean.toUpperCase(), is_short: shortHint };
  }

  const parsed = parseDpt(dpt);
  const main = parsed?.main ?? null;
  const sub = parsed?.sub ?? null;

  if (main === 1 || (!main && objectSize === '1 Bit')) {
    const lower = trimmed.toLowerCase();
    if (['1', 'on', 'true', 'enable', 'down', 'open', 'start', 'active', 'occupied'].includes(lower)) {
      return { payload_hex: '01', is_short: true };
    }
    if (['0', 'off', 'false', 'disable', 'up', 'closed', 'close', 'stop', 'inactive'].includes(lower)) {
      return { payload_hex: '00', is_short: true };
    }
    throw new Error('Expected On/Off or 1/0 for 1-bit DPT.');
  }

  if (main === 5) {
    const num = Number(trimmed.replace(/%$/, '').trim());
    if (!Number.isFinite(num)) throw new Error('Expected a number for DPT 5.');
    const byteVal =
      sub === 1
        ? Math.max(0, Math.min(255, Math.round((num / 100) * 255)))
        : sub === 3
          ? Math.max(0, Math.min(255, Math.round((num / 360) * 255)))
          : Math.max(0, Math.min(255, Math.round(num)));
    return { payload_hex: bytesToHex([byteVal]), is_short: false };
  }

  if (main === 6) {
    const num = Math.max(-128, Math.min(127, Math.round(Number(trimmed))));
    if (!Number.isFinite(num)) throw new Error('Expected an integer (-128..127) for DPT 6.');
    return { payload_hex: bytesToHex([num < 0 ? 256 + num : num]), is_short: false };
  }

  if (main === 7 || main === 8) {
    const num = Math.round(Number(trimmed));
    if (!Number.isFinite(num)) throw new Error(`Expected an integer for DPT ${main}.`);
    const u16 =
      main === 7
        ? Math.max(0, Math.min(65535, num))
        : Math.max(-32768, Math.min(32767, num)) & 0xffff;
    return { payload_hex: bytesToHex([(u16 >> 8) & 0xff, u16 & 0xff]), is_short: false };
  }

  if (main === 9) {
    const num = Number(trimmed);
    if (!Number.isFinite(num)) throw new Error('Expected a number for DPT 9.');
    return { payload_hex: bytesToHex(encodeDpt9(num)), is_short: false };
  }

  if (main === 12 || main === 13 || main === 14) {
    const num = Number(trimmed);
    if (!Number.isFinite(num)) throw new Error(`Expected a number for DPT ${main}.`);
    const buf = new ArrayBuffer(4);
    const view = new DataView(buf);
    if (main === 12) view.setUint32(0, num, false);
    else if (main === 13) view.setInt32(0, Math.round(num), false);
    else view.setFloat32(0, num, false);
    return { payload_hex: bytesToHex(Array.from(new Uint8Array(buf))), is_short: false };
  }

  if (main === 16) {
    const bytes = new Array<number>(14).fill(0);
    for (let i = 0; i < Math.min(14, trimmed.length); i++) {
      bytes[i] = trimmed.charCodeAt(i) & 0x7f;
    }
    return { payload_hex: bytesToHex(bytes), is_short: false };
  }

  if (main === 17 || main === 18) {
    const num = Math.round(Number(trimmed.replace(/^scene\s*/i, '')));
    if (!Number.isFinite(num) || num < 1 || num > 64) {
      throw new Error('Expected scene number 1..64.');
    }
    return { payload_hex: bytesToHex([num - 1]), is_short: false };
  }

  // Generic hex fallback (e.g. "01" or "0C 1A")
  const cleanHex = trimmed.replace(/\s+/g, '');
  if (/^[0-9a-fA-F]+$/.test(cleanHex) && cleanHex.length % 2 === 0) {
    const bytes = hexToBytes(cleanHex);
    return {
      payload_hex: cleanHex.toUpperCase(),
      is_short: bytes.length === 1 && bytes[0] <= 0x3f && objectSize === '1 Bit',
    };
  }

  throw new Error('Unsupported DPT format; enter hex prefixed with 0x (e.g. 0x01).');
}
