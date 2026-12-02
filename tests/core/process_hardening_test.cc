#include "core/process_hardening.h"

#include <gtest/gtest.h>

#include <cstdlib>

#include "core/core_status.h"

#if !defined(_WIN32)
#include <sys/resource.h>
#endif
#if defined(__linux__)
#include <sys/prctl.h>
#endif

namespace {

// Runs in a child process (see the death test below), so hardening does not
// leak into the other tests. Exits 0 if HardenProcess did its job.
[[noreturn]] void HardenAndCheck() {
  if (HardenProcess() != CoreStatus::kOk) {
    std::_Exit(1);
  }
#if !defined(_WIN32)
  rlimit core{};
  if (getrlimit(RLIMIT_CORE, &core) != 0 || core.rlim_cur != 0 ||
      core.rlim_max != 0) {
    std::_Exit(2);
  }
#endif
#if defined(__linux__)
  if (prctl(PR_GET_DUMPABLE, 0, 0, 0, 0) != 0) {
    std::_Exit(3);
  }
#endif
  std::_Exit(0);
}

}  // namespace

TEST(ProcessHardeningDeathTest, HardensTheProcess) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_EXIT(HardenAndCheck(), testing::ExitedWithCode(0), "");
}
