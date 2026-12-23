import type { FileRef } from '@/types/contracts'

export type SignatureValue =
  | { kind: 'drawn'; dataUrl: string }
  | { kind: 'typed'; text: string }
  | { kind: 'file'; file: FileRef }
  | null
