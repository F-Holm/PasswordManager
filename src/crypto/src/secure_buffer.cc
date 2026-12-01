#include "crypto/secure_buffer.h"

#include <utility>

#include "crypto/crypto.h"

SecureBuffer::SecureBuffer(std::size_t size)
    // make_unique value-initializes, i.e. zeroes, the bytes.
    // NOLINTNEXTLINE(modernize-avoid-c-arrays): runtime-sized array.
    : data_(size > 0 ? std::make_unique<std::byte[]>(size) : nullptr),
      size_(size) {
}

SecureBuffer::~SecureBuffer() noexcept {
  Reset();
}

SecureBuffer::SecureBuffer(SecureBuffer&& other) noexcept
    : data_(std::move(other.data_)), size_(std::exchange(other.size_, 0)) {
}

SecureBuffer& SecureBuffer::operator=(SecureBuffer&& other) noexcept {
  if (this != &other) {
    Reset();
    data_ = std::move(other.data_);
    size_ = std::exchange(other.size_, 0);
  }
  return *this;
}

std::span<std::byte> SecureBuffer::Bytes() noexcept {
  return {data_.get(), size_};
}

std::span<const std::byte> SecureBuffer::Bytes() const noexcept {
  return {data_.get(), size_};
}

std::size_t SecureBuffer::Size() const noexcept {
  return size_;
}

bool SecureBuffer::Empty() const noexcept {
  return size_ == 0;
}

void SecureBuffer::Reset() noexcept {
  if (data_ != nullptr) {
    Crypto::SecureClear(Bytes());
  }
  data_.reset();
  size_ = 0;
}
