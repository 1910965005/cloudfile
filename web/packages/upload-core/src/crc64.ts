// CRC-64/NVME (reflected polynomial 0x9A6C9329AC4BC9B5, init/xorout all ones).
// Implemented with 32-bit halving tables so 16 MiB upload parts stay fast
// without BigInt work per input byte.

const POLY_LO = 0xac4bc9b5;
const POLY_HI = 0x9a6c9329;

const TABLE_LO = new Uint32Array(256);
const TABLE_HI = new Uint32Array(256);
for (let index = 0; index < 256; index += 1) {
  let lo = index;
  let hi = 0;
  for (let bit = 0; bit < 8; bit += 1) {
    const lsb = lo & 1;
    const nextLo = ((lo >>> 1) | ((hi & 1) << 31)) >>> 0;
    const nextHi = hi >>> 1;
    lo = (nextLo ^ (lsb ? POLY_LO : 0)) >>> 0;
    hi = (nextHi ^ (lsb ? POLY_HI : 0)) >>> 0;
  }
  TABLE_LO[index] = lo;
  TABLE_HI[index] = hi;
}

export function crc64Nvme(data: Uint8Array): bigint {
  let lo = 0xffffffff;
  let hi = 0xffffffff;
  for (let index = 0; index < data.length; index += 1) {
    const tableIndex = (lo ^ data[index]) & 0xff;
    const oldLo = lo;
    const oldHi = hi;
    lo = (((oldLo >>> 8) | ((oldHi & 0xff) << 24)) ^ TABLE_LO[tableIndex]) >>> 0;
    hi = ((oldHi >>> 8) ^ TABLE_HI[tableIndex]) >>> 0;
  }
  lo = (lo ^ 0xffffffff) >>> 0;
  hi = (hi ^ 0xffffffff) >>> 0;
  return (BigInt(hi) << 32n) | BigInt(lo);
}

const BASE64_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

function base64(bytes: Uint8Array): string {
  let output = "";
  for (let index = 0; index < bytes.length; index += 3) {
    const first = bytes[index];
    const second = index + 1 < bytes.length ? bytes[index + 1] : 0;
    const third = index + 2 < bytes.length ? bytes[index + 2] : 0;
    output += BASE64_ALPHABET[first >> 2];
    output += BASE64_ALPHABET[((first & 3) << 4) | (second >> 4)];
    output += index + 1 < bytes.length ? BASE64_ALPHABET[((second & 15) << 2) | (third >> 6)] : "=";
    output += index + 2 < bytes.length ? BASE64_ALPHABET[third & 63] : "=";
  }
  return output;
}

/** Return the base64-encoded big-endian CRC64NVME value used by S3 headers. */
export function crc64NvmeBase64(data: Uint8Array): string {
  const value = crc64Nvme(data);
  const bytes = new Uint8Array(8);
  for (let index = 0; index < 8; index += 1) {
    bytes[index] = Number((value >> BigInt((7 - index) * 8)) & 0xffn);
  }
  return base64(bytes);
}
