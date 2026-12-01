#include "types/account_view.h"

#include "types/account_size.h"

AccountView::AccountView(AccountBinary& account) noexcept
    : description(account.description),
      email(account.data.Bytes().first(AccountSize::kEmail)),
      user_name(account.data.Bytes().subspan(AccountSize::kEmail,
                                             AccountSize::kUsername)),
      password(account.data.Bytes().subspan(
          AccountSize::kEmail + AccountSize::kUsername,
          AccountSize::kPassword)),
      extra(account.data.Bytes().subspan(
          AccountSize::kEmail + AccountSize::kUsername + AccountSize::kPassword,
          AccountSize::kExtra)) {
}

void AccountView::Clear() noexcept {
  description = {};
  email = {};
  user_name = {};
  password = {};
  extra = {};
}

AccountView::~AccountView() noexcept {
  this->Clear();
}
