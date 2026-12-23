// Regenerates tests/contracts/requests.json from the typed samples.
// Usage: bun scripts/export-contracts.ts
import { writeFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { CONTRACT_SAMPLES } from '../src/types/contract-samples'

const dir = join(import.meta.dirname, '..', 'tests', 'contracts')
mkdirSync(dir, { recursive: true })
writeFileSync(join(dir, 'requests.json'), JSON.stringify(CONTRACT_SAMPLES, null, 2) + '\n')
console.log(`wrote ${CONTRACT_SAMPLES.length} samples`)
