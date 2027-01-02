-- Only an issuer that signed the accepted certificate is kept from now on, and whether an old one
-- did can't be told any more. What the user accepted stays. A renewed certificate is asked about
-- once.
UPDATE ranchers SET trusted_issuer = NULL;
UPDATE vpns SET trusted_issuer = NULL;
