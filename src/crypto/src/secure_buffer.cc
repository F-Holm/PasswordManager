#include "crypto/secure_buffer.h"

#include <cstring>
#include <new>
#include <utility>

#include "crypto/crypto.h"

SecureBuffer::SecureBuffer(std::size_t size) {
  if (size == 0) {
    return;
  }
  data_ = static_cast<std::byte*>(Crypto::SecureAlloc(size));
  if (data_ == nullptr) {
    throw std::bad_alloc();
  }
  // SecureAlloc fills new memory with garbage, not zeros.
  std::memset(data_, 0, size);
  size_ = size;
}

SecureBuffer::~SecureBuffer() noexcept {
  Reset();
}

SecureBuffer::SecureBuffer(SecureBuffer&& other) noexcept
    : data_(std::exchange(other.data_, nullptr)),
      size_(std::exchange(other.size_, 0)) {
}

SecureBuffer& SecureBuffer::operator=(SecureBuffer&& other) noexcept {
  if (this != &other) {
    Reset();
    data_ = std::exchange(other.data_, nullptr);
    size_ = std::exchange(other.size_, 0);
  }
  return *this;
}

std::span<std::byte> SecureBuffer::Bytes() noexcept {
  return {data_, size_};
}

std::span<const std::byte> SecureBuffer::Bytes() const noexcept {
  return {data_, size_};
}

std::size_t SecureBuffer::Size() const noexcept {
  return size_;
}

bool SecureBuffer::Empty() const noexcept {
  return size_ == 0;
}

void SecureBuffer::Reset() noexcept {
  // SecureFree wipes the block before releasing it.
  Crypto::SecureFree(data_);
  data_ = nullptr;
  size_ = 0;
}
