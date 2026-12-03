#include "crypto/secure_buffer.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <cstddef>
#include <utility>

#if defined(__linux__)
#include <sys/resource.h>

#include <fstream>
#include <optional>
#include <string>
#endif

namespace {

bool AllZero(const SecureBuffer& buffer) {
  return std::ranges::all_of(buffer.Bytes(),
                             [](std::byte b) { return b == std::byte{0}; });
}

#if defined(__linux__)
#if defined(__SANITIZE_ADDRESS__) || defined(__SANITIZE_THREAD__)
constexpr bool kUnderSanitizer = true;
#elif defined(__has_feature)
constexpr bool kUnderSanitizer =
    __has_feature(address_sanitizer) || __has_feature(thread_sanitizer);
#else
constexpr bool kUnderSanitizer = false;
#endif

// The process's locked memory in KiB, from the VmLck line of
// /proc/self/status.
std::optional<long> LockedKib() {
  std::ifstream status("/proc/self/status");
  std::string key;
  while (status >> key) {
    if (key == "VmLck:") {
      long kib = 0;
      status >> kib;
      return kib;
    }
    status.ignore(1 << 10, '\n');
  }
  return std::nullopt;
}
#endif

}  // namespace

TEST(SecureBufferTest, DefaultIsEmpty) {
  const SecureBuffer buffer;
  EXPECT_TRUE(buffer.Empty());
  EXPECT_EQ(buffer.Size(), 0U);
  EXPECT_TRUE(buffer.Bytes().empty());
}

TEST(SecureBufferTest, AllocatesZeroedBytes) {
  const SecureBuffer buffer(64);
  EXPECT_FALSE(buffer.Empty());
  EXPECT_EQ(buffer.Size(), 64U);
  EXPECT_EQ(buffer.Bytes().size(), 64U);
  EXPECT_TRUE(AllZero(buffer));
}

TEST(SecureBufferTest, ZeroSizeIsEmpty) {
  const SecureBuffer buffer(0);
  EXPECT_TRUE(buffer.Empty());
  EXPECT_EQ(buffer.Bytes().data(), nullptr);
}

TEST(SecureBufferTest, BytesAreWritable) {
  SecureBuffer buffer(4);
  buffer.Bytes()[2] = std::byte{0x7F};
  EXPECT_EQ(std::as_const(buffer).Bytes()[2], std::byte{0x7F});
}

TEST(SecureBufferTest, MoveConstructionTransfersOwnership) {
  SecureBuffer source(8);
  source.Bytes()[0] = std::byte{0x11};
  const std::byte* data = source.Bytes().data();

  const SecureBuffer moved(std::move(source));
  EXPECT_EQ(moved.Bytes().data(), data);
  EXPECT_EQ(moved.Size(), 8U);
  EXPECT_EQ(moved.Bytes()[0], std::byte{0x11});
  // NOLINTNEXTLINE(bugprone-use-after-move): checking the moved-from state.
  EXPECT_TRUE(source.Empty());
}

TEST(SecureBufferTest, MoveAssignmentReplacesContents) {
  SecureBuffer target(4);
  SecureBuffer source(16);
  source.Bytes()[15] = std::byte{0x22};

  target = std::move(source);
  EXPECT_EQ(target.Size(), 16U);
  EXPECT_EQ(target.Bytes()[15], std::byte{0x22});
  // NOLINTNEXTLINE(bugprone-use-after-move): checking the moved-from state.
  EXPECT_TRUE(source.Empty());
}

TEST(SecureBufferTest, ResetEmptiesBuffer) {
  SecureBuffer buffer(32);
  buffer.Bytes()[0] = std::byte{0x33};
  buffer.Reset();
  EXPECT_TRUE(buffer.Empty());
  EXPECT_TRUE(buffer.Bytes().empty());
  buffer.Reset();  // Idempotent.
  EXPECT_TRUE(buffer.Empty());
}

TEST(SecureBufferTest, StartsZeroedEvenAfterReuse) {
  // Freed blocks are wiped and new ones zeroed, so reallocating never
  // exposes earlier contents.
  for (int i = 0; i < 4; ++i) {
    SecureBuffer buffer(256);
    EXPECT_TRUE(AllZero(buffer));
    std::ranges::fill(buffer.Bytes(), std::byte{0xEE});
  }
}

TEST(SecureBufferDeathTest, WritingPastTheEndHitsTheGuardPage) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_DEATH(
      {
        SecureBuffer buffer(64);
        // volatile: keep the compiler from dropping the out-of-bounds write.
        volatile std::byte* data = buffer.Bytes().data();
        data[buffer.Size()] = std::byte{1};
      },
      "");
}

TEST(SecureBufferDeathTest, WritingBeforeTheStartIsCaughtOnFree) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_DEATH(
      {
        SecureBuffer buffer(64);
        // Overwrites the canary in front of the data; freeing checks it.
        volatile std::byte* data = buffer.Bytes().data();
        *(data - 1) = ~*(data - 1);
        buffer.Reset();
      },
      "");
}

#if defined(__linux__)
TEST(SecureBufferTest, MemoryIsLocked) {
  if (kUnderSanitizer) {
    GTEST_SKIP() << "ASan and TSan turn mlock into a no-op";
  }
  constexpr std::size_t kSize = std::size_t{16} << 10;  // 16 KiB
  rlimit limit{};
  ASSERT_EQ(getrlimit(RLIMIT_MEMLOCK, &limit), 0);
  if (limit.rlim_cur != RLIM_INFINITY && limit.rlim_cur < (kSize << 2)) {
    GTEST_SKIP() << "RLIMIT_MEMLOCK too low to lock " << kSize << " bytes";
  }

  const auto before = LockedKib();
  ASSERT_TRUE(before.has_value());
  const SecureBuffer buffer(kSize);
  const auto during = LockedKib();
  ASSERT_TRUE(during.has_value());
  EXPECT_GE(*during - *before, static_cast<long>(kSize >> 10));
}
#endif

TEST(SecureBufferAccessTest, StartsReadWrite) {
  const SecureBuffer buffer(16);
  EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kReadWrite);
}

TEST(SecureBufferAccessTest, EmptyBufferAcceptsAnyAccess) {
  SecureBuffer buffer;
  EXPECT_TRUE(buffer.SetAccess(Crypto::SecureAccess::kNone));
  EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kReadWrite);
}

TEST(SecureBufferAccessTest, ReadOnlyIsReadable) {
  SecureBuffer buffer(16);
  buffer.Bytes()[3] = std::byte{0x5A};
  ASSERT_TRUE(buffer.SetAccess(Crypto::SecureAccess::kReadOnly));
  EXPECT_EQ(std::as_const(buffer).Bytes()[3], std::byte{0x5A});
}

TEST(SecureBufferAccessTest, ScopedAccessRestoresPreviousAccess) {
  SecureBuffer buffer(16);
  buffer.Bytes()[0] = std::byte{0x42};
  ASSERT_TRUE(buffer.SetAccess(Crypto::SecureAccess::kNone));
  {
    const SecureBuffer::ScopedAccess read(buffer,
                                          Crypto::SecureAccess::kReadOnly);
    ASSERT_TRUE(read.Ok());
    EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kReadOnly);
    EXPECT_EQ(std::as_const(buffer).Bytes()[0], std::byte{0x42});
    {
      const SecureBuffer::ScopedAccess write(buffer,
                                             Crypto::SecureAccess::kReadWrite);
      ASSERT_TRUE(write.Ok());
      buffer.Bytes()[0] = std::byte{0x43};
    }
    EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kReadOnly);
    EXPECT_EQ(std::as_const(buffer).Bytes()[0], std::byte{0x43});
  }
  EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kNone);
}

TEST(SecureBufferAccessTest, MoveKeepsAccess) {
  SecureBuffer source(16);
  ASSERT_TRUE(source.SetAccess(Crypto::SecureAccess::kNone));
  SecureBuffer moved(std::move(source));
  EXPECT_EQ(moved.Access(), Crypto::SecureAccess::kNone);
  // NOLINTNEXTLINE(bugprone-use-after-move): checking the moved-from state.
  EXPECT_EQ(source.Access(), Crypto::SecureAccess::kReadWrite);

  SecureBuffer target(8);
  target = std::move(moved);
  EXPECT_EQ(target.Access(), Crypto::SecureAccess::kNone);
}

TEST(SecureBufferAccessTest, InaccessibleBufferCanBeReleased) {
  SecureBuffer buffer(16);
  ASSERT_TRUE(buffer.SetAccess(Crypto::SecureAccess::kNone));
  buffer.Reset();
  EXPECT_TRUE(buffer.Empty());
  EXPECT_EQ(buffer.Access(), Crypto::SecureAccess::kReadWrite);

  SecureBuffer destroyed(16);
  ASSERT_TRUE(destroyed.SetAccess(Crypto::SecureAccess::kNone));
}  // Destroyed while inaccessible.

TEST(SecureBufferAccessDeathTest, ReadingInaccessibleBufferCrashes) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_DEATH(
      {
        SecureBuffer buffer(16);
        (void)buffer.SetAccess(Crypto::SecureAccess::kNone);
        const volatile std::byte* data = buffer.Bytes().data();
        (void)data[0];
      },
      "");
}

TEST(SecureBufferAccessDeathTest, WritingReadOnlyBufferCrashes) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_DEATH(
      {
        SecureBuffer buffer(16);
        (void)buffer.SetAccess(Crypto::SecureAccess::kReadOnly);
        volatile std::byte* data = buffer.Bytes().data();
        data[0] = std::byte{1};
      },
      "");
}

TEST(SecureBufferAccessDeathTest, ReadingAfterScopedAccessEndsCrashes) {
  GTEST_FLAG_SET(death_test_style, "threadsafe");
  EXPECT_DEATH(
      {
        SecureBuffer buffer(16);
        (void)buffer.SetAccess(Crypto::SecureAccess::kNone);
        {
          const SecureBuffer::ScopedAccess read(
              buffer, Crypto::SecureAccess::kReadOnly);
        }
        const volatile std::byte* data = buffer.Bytes().data();
        (void)data[0];
      },
      "");
}
