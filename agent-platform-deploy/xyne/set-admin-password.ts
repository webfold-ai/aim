// Set a known password for the seeded xyne admin, using the app's own hashing util.
//
// The repo's seed creates admin@xyne.ai but never sets a password (it only sets
// authProvider/providerUserId), so the documented `admin@xyne.ai` / `xynelocal@123`
// credentials cannot log in. The verifier reads member.passwordHash off org_members,
// so we set it there as well as on users.
//
// Usage: DATABASE_URL=... pnpm exec tsx set-admin-password.ts <email> <password>
import { PrismaClient } from '@prisma/client';
import { hashPassword } from './src/utils/passwordUtils';

const prisma = new PrismaClient();

async function main() {
  const [email, password] = process.argv.slice(2);
  if (!email || !password) {
    console.error('usage: tsx set-admin-password.ts <email> <password>');
    process.exit(1);
  }

  const hash = await hashPassword(password);

  // Only org_members carries passwordHash; User has no such column (verified: prisma
  // rejects it with "Unknown argument `passwordHash`").
  const m = await prisma.orgMember.updateMany({ where: { email }, data: { passwordHash: hash } });

  console.log(`org_members updated: ${m.count}`);
  console.log(`hash prefix: ${hash.slice(0, 12)}...`);
}

main()
  .catch((e) => {
    console.error('FAILED:', e?.message ?? e);
    process.exit(1);
  })
  .finally(() => prisma.$disconnect());