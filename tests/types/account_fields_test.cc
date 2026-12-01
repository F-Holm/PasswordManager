#include "types/account_fields.h"

#include <gtest/gtest.h>

#include <cstddef>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>

#include "crypto/secure_buffer.h"
#include "types/account_size.h"

namespace {

// Offsets inside the serialized form (see AccountFields).
constexpr std::size_t kCountOffset = 1;
constexpr std::size_t kFirstFieldOffset = 5;
constexpr std::size_t kFieldOverhead = 1 + AccountSize::kFieldName + 4;

SecureBuffer Serialize(const AccountFields& fields) {
  SecureBuffer out;
  fields.Serialize(out);
  return out;
}

AccountFields RoundTrip(const AccountFields& fields) {
  const SecureBuffer data = Serialize(fields);
  AccountFields parsed;
  EXPECT_TRUE(AccountFields::Parse(data.Bytes(), parsed));
  return parsed;
}

void ExpectField(const AccountFields& fields, std::size_t index, FieldType type,
                 std::string_view name, std::string_view value) {
  ASSERT_LT(index, fields.Size());
  const FieldView field = fields.Get(index);
  EXPECT_EQ(field.type, type);
  EXPECT_EQ(field.name, name);
  EXPECT_EQ(field.value, value);
}

void WriteU32(std::span<std::byte> bytes, std::size_t offset,
              std::uint32_t value) {
  for (std::size_t i = 0; i < 4; ++i) {
    bytes[offset + i] = static_cast<std::byte>((value >> (8 * i)) & 0xFFU);
  }
}

TEST(AccountFieldsTest, StartsEmpty) {
  const AccountFields fields;
  EXPECT_TRUE(fields.Empty());
  EXPECT_EQ(fields.Size(), 0U);
  EXPECT_EQ(fields.SerializedSize(), 5U);
}

TEST(AccountFieldsTest, AppendKeepsOrder) {
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kText, "Username", "me"));
  ASSERT_TRUE(fields.Append(FieldType::kUrl, "Site", "https://example.com"));
  ASSERT_EQ(fields.Size(), 2U);
  ExpectField(fields, 0, FieldType::kText, "Username", "me");
  ExpectField(fields, 1, FieldType::kUrl, "Site", "https://example.com");
}

TEST(AccountFieldsTest, SerializedSizeCountsEveryField) {
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kText, "a", "12345"));
  ASSERT_TRUE(fields.Append(FieldType::kText, "b", ""));
  EXPECT_EQ(fields.SerializedSize(), 5 + (kFieldOverhead + 5) + kFieldOverhead);
}

TEST(AccountFieldsTest, ClearRemovesEveryField) {
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kText, "a", "b"));
  fields.Clear();
  EXPECT_TRUE(fields.Empty());
  EXPECT_EQ(fields.SerializedSize(), 5U);
}

TEST(AccountFieldsTest, RejectsNameLongerThanLimit) {
  AccountFields fields;
  const std::string name(AccountSize::kFieldName + 1, 'n');
  EXPECT_FALSE(fields.Append(FieldType::kText, name, "v"));
  EXPECT_TRUE(fields.Empty());
}

TEST(AccountFieldsTest, RejectsNameWithNul) {
  AccountFields fields;
  EXPECT_FALSE(
      fields.Append(FieldType::kText, std::string_view("a\0b", 3), "v"));
  EXPECT_TRUE(fields.Empty());
}

TEST(AccountFieldsTest, RejectsValueLongerThanLimit) {
  AccountFields fields;
  const std::string value(AccountSize::kMaxFieldValue + 1, 'v');
  EXPECT_FALSE(fields.Append(FieldType::kNote, "n", value));
  EXPECT_TRUE(fields.Empty());
}

TEST(AccountFieldsTest, RejectsFieldsBeyondMaxData) {
  AccountFields fields;
  const std::string value(AccountSize::kMaxFieldValue, 'v');
  std::size_t appended = 0;
  while (fields.Append(FieldType::kNote, "n", value)) {
    ++appended;
  }
  EXPECT_EQ(appended, AccountSize::kMaxData /
                          (kFieldOverhead + AccountSize::kMaxFieldValue));
  EXPECT_EQ(fields.Size(), appended);
  EXPECT_LE(fields.SerializedSize(), AccountSize::kMaxData);
  // A small field still fits where a big one did not.
  EXPECT_TRUE(fields.Append(FieldType::kText, "n", "v"));
}

TEST(AccountFieldsTest, RoundTripsNoFields) {
  const AccountFields parsed = RoundTrip(AccountFields());
  EXPECT_TRUE(parsed.Empty());
}

TEST(AccountFieldsTest, RoundTripsSeveralFields) {
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kEmail, "Email", "me@example.com"));
  ASSERT_TRUE(fields.Append(FieldType::kText, "Password", "s3cr3t!"));
  ASSERT_TRUE(fields.Append(FieldType::kNote, "Notes", "line 1\nline 2"));
  ASSERT_TRUE(fields.Append(FieldType::kTotp, "", ""));

  const AccountFields parsed = RoundTrip(fields);
  ASSERT_EQ(parsed.Size(), 4U);
  ExpectField(parsed, 0, FieldType::kEmail, "Email", "me@example.com");
  ExpectField(parsed, 1, FieldType::kText, "Password", "s3cr3t!");
  ExpectField(parsed, 2, FieldType::kNote, "Notes", "line 1\nline 2");
  ExpectField(parsed, 3, FieldType::kTotp, "", "");
}

TEST(AccountFieldsTest, RoundTripsLimitSizedNameAndValue) {
  const std::string name(AccountSize::kFieldName, 'n');
  const std::string value(AccountSize::kMaxFieldValue, 'v');
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kNote, name, value));

  const AccountFields parsed = RoundTrip(fields);
  ExpectField(parsed, 0, FieldType::kNote, name, value);
}

TEST(AccountFieldsTest, RoundTripsBinaryValue) {
  const std::string value("a\0b\xff", 4);
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kText, "bytes", value));
  ExpectField(RoundTrip(fields), 0, FieldType::kText, "bytes", value);
}

TEST(AccountFieldsTest, KeepsUnknownTypes) {
  const auto unknown = static_cast<FieldType>(200);
  AccountFields fields;
  ASSERT_TRUE(fields.Append(unknown, "future", "value"));
  ExpectField(RoundTrip(fields), 0, unknown, "future", "value");
}

TEST(AccountFieldsTest, SmallAccountsShareTheMinimumSize) {
  AccountFields empty;
  AccountFields several;
  for (int i = 0; i < 10; ++i) {
    ASSERT_TRUE(several.Append(FieldType::kText, "name", "some value"));
  }
  EXPECT_EQ(Serialize(empty).Size(), AccountSize::kMinData);
  EXPECT_EQ(Serialize(several).Size(), AccountSize::kMinData);
}

TEST(AccountFieldsTest, PadsToNextPowerOfTwoAboveMinimum) {
  AccountFields fields;
  const std::string value(AccountSize::kMinData, 'v');
  ASSERT_TRUE(fields.Append(FieldType::kNote, "n", value));
  EXPECT_EQ(Serialize(fields).Size(), 2 * AccountSize::kMinData);
}

TEST(AccountFieldsTest, PaddedSizeBoundaries) {
  EXPECT_EQ(PaddedSize(0), AccountSize::kMinData);
  EXPECT_EQ(PaddedSize(AccountSize::kMinData), AccountSize::kMinData);
  EXPECT_EQ(PaddedSize(AccountSize::kMinData + 1), 2 * AccountSize::kMinData);
  EXPECT_EQ(PaddedSize(AccountSize::kMaxData), AccountSize::kMaxData);
  EXPECT_EQ(PaddedSize(AccountSize::kMaxData + 1), 0U);
}

TEST(AccountFieldsTest, ValidPaddedSizes) {
  EXPECT_TRUE(IsValidPaddedSize(AccountSize::kMinData));
  EXPECT_TRUE(IsValidPaddedSize(2 * AccountSize::kMinData));
  EXPECT_TRUE(IsValidPaddedSize(AccountSize::kMaxData));
  EXPECT_FALSE(IsValidPaddedSize(0));
  EXPECT_FALSE(IsValidPaddedSize(AccountSize::kMinData / 2));
  EXPECT_FALSE(IsValidPaddedSize(AccountSize::kMinData + 1));
  EXPECT_FALSE(IsValidPaddedSize(2 * AccountSize::kMaxData));
}

class AccountFieldsParseTest : public ::testing::Test {
 protected:
  // One field, "name" = "value", serialized.
  SecureBuffer data;

  void SetUp() override {
    AccountFields fields;
    ASSERT_TRUE(fields.Append(FieldType::kText, "name", "value"));
    fields.Serialize(data);
  }

  bool Parses() const {
    AccountFields out;
    return AccountFields::Parse(data.Bytes(), out);
  }
};

TEST_F(AccountFieldsParseTest, AcceptsUnmodifiedData) {
  EXPECT_TRUE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsInvalidSize) {
  AccountFields out;
  EXPECT_FALSE(AccountFields::Parse(data.Bytes().first(data.Size() - 1), out));
  EXPECT_FALSE(AccountFields::Parse({}, out));
}

TEST_F(AccountFieldsParseTest, RejectsUnknownFormatVersion) {
  data.Bytes()[0] = std::byte{AccountFields::kFormatVersion + 1};
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsCountLargerThanData) {
  WriteU32(data.Bytes(), kCountOffset, 0xFFFFFFFFU);
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsCountThatCannotFit) {
  // One more field than the buffer could hold even if they were all empty.
  WriteU32(data.Bytes(), kCountOffset,
           static_cast<std::uint32_t>(
               (data.Size() - kFirstFieldOffset) / kFieldOverhead + 1));
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsFieldRunningPastTheEnd) {
  // The second field claims a value that does not fit in what is left.
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kText, "a", "b"));
  ASSERT_TRUE(fields.Append(FieldType::kText, "c", "d"));
  SecureBuffer two;
  fields.Serialize(two);
  const std::size_t second_value_size_offset =
      kFirstFieldOffset + kFieldOverhead + 1 + kFieldOverhead - 4;
  WriteU32(two.Bytes(), second_value_size_offset,
           static_cast<std::uint32_t>(two.Size()));
  AccountFields out;
  EXPECT_FALSE(AccountFields::Parse(two.Bytes(), out));
}

TEST_F(AccountFieldsParseTest, RejectsValueSizeOutOfBounds) {
  const std::size_t value_size_offset =
      kFirstFieldOffset + 1 + AccountSize::kFieldName;
  WriteU32(data.Bytes(), value_size_offset,
           static_cast<std::uint32_t>(data.Size()));
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsValueLongerThanLimit) {
  AccountFields fields;
  ASSERT_TRUE(fields.Append(FieldType::kNote, "n",
                            std::string(AccountSize::kMaxFieldValue, 'v')));
  SecureBuffer big;
  fields.Serialize(big);
  const std::size_t value_size_offset =
      kFirstFieldOffset + 1 + AccountSize::kFieldName;
  // Claim one more byte: it is in bounds (it is padding) but over the limit.
  WriteU32(big.Bytes(), value_size_offset,
           static_cast<std::uint32_t>(AccountSize::kMaxFieldValue + 1));
  AccountFields out;
  EXPECT_FALSE(AccountFields::Parse(big.Bytes(), out));
}

TEST_F(AccountFieldsParseTest, RejectsBytesAfterNameTerminator) {
  data.Bytes()[kFirstFieldOffset + 1 + AccountSize::kFieldName - 1] =
      std::byte{'x'};
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, RejectsNonZeroPadding) {
  data.Bytes()[data.Size() - 1] = std::byte{1};
  EXPECT_FALSE(Parses());
}

TEST_F(AccountFieldsParseTest, LeavesOutputUntouchedOnFailure) {
  AccountFields out;
  ASSERT_TRUE(out.Append(FieldType::kText, "keep", "me"));
  data.Bytes()[0] = std::byte{0};
  EXPECT_FALSE(AccountFields::Parse(data.Bytes(), out));
  ASSERT_EQ(out.Size(), 1U);
  ExpectField(out, 0, FieldType::kText, "keep", "me");
}

}  // namespace
