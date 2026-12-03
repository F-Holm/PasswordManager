#pragma once

#include "core/core_status.h"

// Hardens the calling process for handling secrets. The application calls
// it once at startup, before unlocking any vault; Core never calls it on its
// own, since it changes process-wide settings that belong to the host.
//
// - Linux: disables core dumps (RLIMIT_CORE = 0) and marks the process
//   non-dumpable, which also stops other processes of the same user from
//   attaching with ptrace or reading /proc/<pid>/mem.
// - macOS: disables core dumps (RLIMIT_CORE = 0).
// - Windows: enlarges the process working set so that the memory Core locks
//   for secrets (VirtualLock) fits in it; by default only a few pages can be
//   locked.
//
// Memory locking itself works without this call; where it cannot lock
// (e.g. over the OS limit) secrets still get guard pages and wiping.
//
// kError if any step failed (the steps that succeeded stay in effect).
CoreStatus HardenProcess() noexcept;
