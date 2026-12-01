#pragma once

#include <cstddef>
#include <cstdint>
#include <span>
#include <string_view>
#include <vector>

#include "crypto/secure_buffer.h"

// What kind of value an account field holds, so a user interface can show
// and use it appropriately (every value is treated as a secret regardless).
// The core stores it without interpreting it: values it does not know are
// kept as they are, so newer programs can add kinds without a format change.
enum class FieldType : std::uint8_t {
  kText = 0,
  kEmail = 1,
  kUrl = 2,
  kNote = 3,
  kTotp = 4,
};

// Read-only view of one field. Both strings point into the AccountFields it
// came from and are invalidated by any change to it.
struct FieldView {
  FieldType type;
  std::string_view name;
  std::string_view value;
};

// The fields of an account: an ordered list of (type, name, value), any
// number of them, each name up to AccountSize::kFieldName bytes and each
// value up to AccountSize::kMaxFieldValue bytes.
//
// It serializes to the plaintext of AccountBinary::data:
//
//   u8  format_version
//   u32 count
//   count times:
//     u8   type
//     char name[kFieldName]    NUL-padded
//     u32  value_size
//     u8   value[value_size]
//   zero bytes up to PaddedSize()
//
// Integers are little-endian. Every name and value lives in its own
// SecureBuffer, so nothing is left behind unwiped when fields are added,
// moved or dropped.
class AccountFields {
 public:
  static constexpr std::uint8_t kFormatVersion = 1;

  AccountFields() noexcept = default;
  ~AccountFields() = default;
  AccountFields(const AccountFields&) = delete;
  AccountFields& operator=(const AccountFields&) = delete;
  AccountFields(AccountFields&&) noexcept = default;
  AccountFields& operator=(AccountFields&&) noexcept = default;

  // Adds a field at the end. Returns false, changing nothing, if `name` is
  // longer than AccountSize::kFieldName or contains a NUL byte, if `value`
  // is longer than AccountSize::kMaxFieldValue, or if the serialized fields
  // would no longer fit in AccountSize::kMaxData.
  bool Append(FieldType type, std::string_view name, std::string_view value);

  [[nodiscard]] std::size_t Size() const noexcept;
  [[nodiscard]] bool Empty() const noexcept;
  // The field at `index`, which must be less than Size().
  [[nodiscard]] FieldView Get(std::size_t index) const noexcept;
  // Wipes and removes every field.
  void Clear() noexcept;

  // Bytes the fields take serialized, before padding.
  [[nodiscard]] std::size_t SerializedSize() const noexcept;
  // Serializes the fields, padded to PaddedSize(SerializedSize()), into a
  // freshly allocated `out`.
  void Serialize(SecureBuffer& out) const;
  // Replaces `out` with the fields serialized in `data`. Returns false,
  // leaving `out` untouched, unless `data` is exactly what Serialize would
  // produce for some fields: a valid padded size, a known format version,
  // in-bounds lengths, NUL-padded names and all-zero padding.
  [[nodiscard]] static bool Parse(std::span<const std::byte> data,
                                  AccountFields& out);

 private:
  struct Field {
    FieldType type;
    SecureBuffer name;
    SecureBuffer value;
  };

  static constexpr std::size_t kHeaderSize = 1 + 4;

  std::vector<Field> fields_;
  std::size_t serialized_size_ = kHeaderSize;
};

// Size serialized account data of `size` bytes is padded to:
// AccountSize::kMinData, or the next power of two above it. 0 if `size` is
// larger than AccountSize::kMaxData.
[[nodiscard]] std::size_t PaddedSize(std::size_t size) noexcept;
// Whether `size` is a size PaddedSize can return.
[[nodiscard]] bool IsValidPaddedSize(std::size_t size) noexcept;
