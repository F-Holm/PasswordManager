#include "crypto/secure_allocator.h"

#include <gtest/gtest.h>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <stdexcept>
#include <vector>

namespace {

struct Counted {
  static inline int alive = 0;
  std::int64_t value;

  explicit Counted(std::int64_t v) : value(v) {
    ++alive;
  }
  Counted(const Counted&) = delete;
  Counted& operator=(const Counted&) = delete;
  Counted(Counted&&) = delete;
  Counted& operator=(Counted&&) = delete;
  ~Counted() {
    --alive;
  }
};

struct Throws {
  Throws() {
    throw std::runtime_error("constructor failed");
  }
};

}  // namespace

TEST(SecureAllocatorTest, VectorKeepsContentsAcrossGrowth) {
  std::vector<std::int64_t, SecureAllocator<std::int64_t>> values;
  for (std::int64_t i = 0; i < 1000; ++i) {
    values.push_back(i * 3);
  }
  ASSERT_EQ(values.size(), 1000U);
  for (std::int64_t i = 0; i < 1000; ++i) {
    EXPECT_EQ(values[static_cast<std::size_t>(i)], i * 3);
  }
}

TEST(SecureAllocatorTest, BlocksAreAlignedForTheirType) {
  struct alignas(16) Wide {
    std::byte bytes[48];  // NOLINT(modernize-avoid-c-arrays)
  };
  SecureAllocator<Wide> allocator;
  for (std::size_t n = 1; n <= 5; ++n) {
    Wide* block = allocator.allocate(n);
    EXPECT_EQ(reinterpret_cast<std::uintptr_t>(block) % alignof(Wide), 0U);
    allocator.deallocate(block, n);
  }
}

TEST(SecureAllocatorTest, RejectsOverflowingSizes) {
  SecureAllocator<std::int64_t> allocator;
  EXPECT_THROW((void)allocator.allocate(static_cast<std::size_t>(-1)),
               std::bad_array_new_length);
}

TEST(SecureAllocatorTest, AllInstancesCompareEqual) {
  EXPECT_TRUE(SecureAllocator<int>() == SecureAllocator<double>());
}

TEST(MakeSecureUniqueTest, ConstructsAndDestroys) {
  Counted::alive = 0;
  {
    const SecureUniquePtr<Counted> ptr = MakeSecureUnique<Counted>(42);
    ASSERT_NE(ptr, nullptr);
    EXPECT_EQ(ptr->value, 42);
    EXPECT_EQ(Counted::alive, 1);
  }
  EXPECT_EQ(Counted::alive, 0);
}

TEST(MakeSecureUniqueTest, ResetDestroysEarly) {
  Counted::alive = 0;
  SecureUniquePtr<Counted> ptr = MakeSecureUnique<Counted>(7);
  ptr.reset();
  EXPECT_EQ(ptr, nullptr);
  EXPECT_EQ(Counted::alive, 0);
}

TEST(MakeSecureUniqueTest, PropagatesConstructorExceptions) {
  EXPECT_THROW((void)MakeSecureUnique<Throws>(), std::runtime_error);
}
