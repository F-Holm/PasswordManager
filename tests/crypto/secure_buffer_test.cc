#include "crypto/secure_buffer.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <cstddef>
#include <utility>

namespace {

bool AllZero(const SecureBuffer& buffer) {
  return std::ranges::all_of(buffer.Bytes(),
                             [](std::byte b) { return b == std::byte{0}; });
}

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
