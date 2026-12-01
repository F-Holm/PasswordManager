#include "types/account_fields.h"

#include <algorithm>
#include <bit>
#include <cstring>
#include <utility>

#include "types/account_size.h"

namespace {

// type + name + value_size; the value follows.
constexpr std::size_t kFieldOverhead = 1 + AccountSize::kFieldName + 4;

void WriteU32(std::span<std::byte> out, std::size_t& offset,
              std::uint32_t value) noexcept {
  for (std::size_t i = 0; i < 4; ++i) {
    out[offset + i] = static_cast<std::byte>((value >> (8 * i)) & 0xFFU);
  }
  offset += 4;
}

std::uint32_t ReadU32(std::span<const std::byte> in,
                      std::size_t& offset) noexcept {
  std::uint32_t value = 0;
  for (std::size_t i = 0; i < 4; ++i) {
    value |= std::to_integer<std::uint32_t>(in[offset + i]) << (8 * i);
  }
  offset += 4;
  return value;
}

SecureBuffer CopyToSecureBuffer(std::string_view text) {
  SecureBuffer buffer(text.size());
  if (!text.empty()) {
    std::memcpy(buffer.Bytes().data(), text.data(), text.size());
  }
  return buffer;
}

std::string_view AsText(const SecureBuffer& buffer) noexcept {
  const std::span<const std::byte> bytes = buffer.Bytes();
  return {reinterpret_cast<const char*>(bytes.data()), bytes.size()};
}

bool IsZero(std::span<const std::byte> bytes) noexcept {
  return std::ranges::all_of(bytes,
                             [](std::byte b) { return b == std::byte{0}; });
}

}  // namespace

std::size_t PaddedSize(std::size_t size) noexcept {
  if (size > AccountSize::kMaxData) {
    return 0;
  }
  if (size <= AccountSize::kMinData) {
    return AccountSize::kMinData;
  }
  return std::bit_ceil(size);
}

bool IsValidPaddedSize(std::size_t size) noexcept {
  return size >= AccountSize::kMinData && size <= AccountSize::kMaxData &&
         std::has_single_bit(size);
}

bool AccountFields::Append(FieldType type, std::string_view name,
                           std::string_view value) {
  if (name.size() > AccountSize::kFieldName ||
      name.find('\0') != std::string_view::npos ||
      value.size() > AccountSize::kMaxFieldValue) {
    return false;
  }
  const std::size_t new_size = serialized_size_ + kFieldOverhead + value.size();
  if (new_size > AccountSize::kMaxData) {
    return false;
  }

  fields_.push_back(Field{.type = type,
                          .name = CopyToSecureBuffer(name),
                          .value = CopyToSecureBuffer(value)});
  serialized_size_ = new_size;
  return true;
}

std::size_t AccountFields::Size() const noexcept {
  return fields_.size();
}

bool AccountFields::Empty() const noexcept {
  return fields_.empty();
}

FieldView AccountFields::Get(std::size_t index) const noexcept {
  const Field& field = fields_[index];
  return {.type = field.type,
          .name = AsText(field.name),
          .value = AsText(field.value)};
}

void AccountFields::Clear() noexcept {
  fields_.clear();
  serialized_size_ = kHeaderSize;
}

std::size_t AccountFields::SerializedSize() const noexcept {
  return serialized_size_;
}

void AccountFields::Serialize(SecureBuffer& out) const {
  // Append keeps serialized_size_ within kMaxData, so this never yields 0.
  SecureBuffer buffer(PaddedSize(serialized_size_));
  const std::span<std::byte> bytes = buffer.Bytes();

  std::size_t offset = 0;
  bytes[offset++] = std::byte{kFormatVersion};
  WriteU32(bytes, offset, static_cast<std::uint32_t>(fields_.size()));
  for (const Field& field : fields_) {
    bytes[offset++] = static_cast<std::byte>(field.type);
    // The buffer is zeroed, so the name is NUL-padded already.
    std::ranges::copy(field.name.Bytes(), bytes.subspan(offset).begin());
    offset += AccountSize::kFieldName;
    WriteU32(bytes, offset, static_cast<std::uint32_t>(field.value.Size()));
    std::ranges::copy(field.value.Bytes(), bytes.subspan(offset).begin());
    offset += field.value.Size();
  }

  out = std::move(buffer);
}

bool AccountFields::Parse(std::span<const std::byte> data, AccountFields& out) {
  if (!IsValidPaddedSize(data.size())) {
    return false;
  }

  std::size_t offset = 0;
  if (data[offset++] != std::byte{kFormatVersion}) {
    return false;
  }
  const std::uint32_t count = ReadU32(data, offset);
  // Bound the count by what the buffer can hold before trusting it with an
  // allocation.
  if (count > (data.size() - kHeaderSize) / kFieldOverhead) {
    return false;
  }

  AccountFields parsed;
  parsed.fields_.reserve(count);
  for (std::uint32_t i = 0; i < count; ++i) {
    if (data.size() - offset < kFieldOverhead) {
      return false;
    }
    const auto type = static_cast<FieldType>(data[offset++]);

    const std::span<const std::byte> raw_name =
        data.subspan(offset, AccountSize::kFieldName);
    offset += AccountSize::kFieldName;
    const auto nul = std::ranges::find(raw_name, std::byte{0});
    const auto name_size =
        static_cast<std::size_t>(std::distance(raw_name.begin(), nul));
    if (!IsZero(raw_name.subspan(name_size))) {
      return false;
    }

    const std::uint32_t value_size = ReadU32(data, offset);
    if (value_size > data.size() - offset) {
      return false;
    }
    const std::span<const std::byte> raw_value =
        data.subspan(offset, value_size);
    offset += value_size;

    const std::string_view name(reinterpret_cast<const char*>(raw_name.data()),
                                name_size);
    const std::string_view value(
        reinterpret_cast<const char*>(raw_value.data()), raw_value.size());
    if (!parsed.Append(type, name, value)) {
      return false;
    }
  }

  if (!IsZero(data.subspan(offset))) {
    return false;
  }
  out = std::move(parsed);
  return true;
}
