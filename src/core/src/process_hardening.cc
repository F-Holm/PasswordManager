#include "core/process_hardening.h"

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <cstddef>
#else
#include <sys/resource.h>
#if defined(__linux__)
#include <sys/prctl.h>
#endif
#endif

namespace {

#if defined(_WIN32)
// Head room added to the working set for locked secrets: the master key,
// the loaded account and the index, a few pages each.
constexpr SIZE_T kLockedWorkingSetExtra = SIZE_T{16} << 20;  // 16 MiB

bool EnlargeWorkingSet() noexcept {
  const HANDLE process = GetCurrentProcess();
  SIZE_T minimum = 0;
  SIZE_T maximum = 0;
  if (GetProcessWorkingSetSize(process, &minimum, &maximum) == 0) {
    return false;
  }
  return SetProcessWorkingSetSize(process, minimum + kLockedWorkingSetExtra,
                                  maximum + kLockedWorkingSetExtra) != 0;
}
#else
bool DisableCoreDumps() noexcept {
  const rlimit none{.rlim_cur = 0, .rlim_max = 0};
  return setrlimit(RLIMIT_CORE, &none) == 0;
}
#endif

}  // namespace

CoreStatus HardenProcess() noexcept {
  bool ok = true;
#if defined(_WIN32)
  ok = EnlargeWorkingSet();
#else
  ok = DisableCoreDumps();
#if defined(__linux__)
  ok = (prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) == 0) && ok;
#endif
#endif
  return ok ? CoreStatus::kOk : CoreStatus::kError;
}
