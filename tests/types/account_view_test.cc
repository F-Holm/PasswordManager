#include "types/account_view.h"

#include <gtest/gtest.h>

#include <cstddef>
#include <cstring>

#include "types/account_size.h"

namespace {

TEST(AccountViewTest, ConstructorCorrectlyMapsOffsets) {
  AccountBinary binary;
  binary.data = SecureBuffer(AccountSize::kData);

  binary.description[0] = std::byte{0xDE};

  binary.data.Bytes()[0] = std::byte{0xE1};
  binary.data.Bytes()[AccountSize::kEmail] = std::byte{0x02};
  binary.data.Bytes()[AccountSize::kEmail + AccountSize::kUsername] =
      std::byte{0x03};

  AccountView view(binary);

  EXPECT_EQ(view.description.data(), binary.description.data());
  EXPECT_EQ(view.description[0], std::byte{0xDE});
  EXPECT_EQ(view.description.size(), AccountSize::kDescription);

  EXPECT_EQ(view.email.data(), binary.data.Bytes().data());
  EXPECT_EQ(view.email[0], std::byte{0xE1});
  EXPECT_EQ(view.email.size(), AccountSize::kEmail);

  EXPECT_EQ(view.user_name.data(),
            binary.data.Bytes().data() + AccountSize::kEmail);
  EXPECT_EQ(view.user_name[0], std::byte{0x02});

  EXPECT_EQ(view.password.data(), binary.data.Bytes().data() +
                                      AccountSize::kEmail +
                                      AccountSize::kUsername);
  EXPECT_EQ(view.password[0], std::byte{0x03});
}

TEST(AccountViewTest, ClearSetsSpansToNull) {
  AccountBinary binary;
  binary.data = SecureBuffer(AccountSize::kData);
  AccountView view(binary);

  ASSERT_NE(view.description.data(), nullptr);

  view.Clear();

  EXPECT_TRUE(view.description.empty());
  EXPECT_EQ(view.description.data(), nullptr);

  EXPECT_TRUE(view.email.empty());
  EXPECT_EQ(view.email.data(), nullptr);

  EXPECT_TRUE(view.password.empty());
  EXPECT_EQ(view.password.data(), nullptr);
}

TEST(AccountViewTest, DestructorInvalidatesViewButPreservesBinary) {
  AccountBinary binary;
  binary.data = SecureBuffer(AccountSize::kData);
  std::memset(binary.description.data(), 0x42, AccountSize::kDescription);

  {
    AccountView view(binary);
    EXPECT_EQ(view.description[0], std::byte{0x42});
  }

  EXPECT_EQ(binary.description[0], std::byte{0x42});
}

}  // namespace