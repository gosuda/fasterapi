from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Literal, TypedDict

SchemaType = Literal["array", "boolean", "integer", "null", "number", "object", "string"]


@dataclass
class BaseModelWithConfig:
    def model_dump(self) -> dict[str, Any]:
        return dict(self.__dict__)


@dataclass
class Contact(BaseModelWithConfig):
    name: str | None = None
    url: str | None = None
    email: str | None = None


@dataclass
class License(BaseModelWithConfig):
    name: str = ""
    identifier: str | None = None
    url: str | None = None


@dataclass
class Info(BaseModelWithConfig):
    title: str = ""
    summary: str | None = None
    description: str | None = None
    termsOfService: str | None = None
    contact: Contact | None = None
    license: License | None = None
    version: str = "0.0.0"


@dataclass
class Reference(BaseModelWithConfig):
    ref: str = ""


@dataclass
class XML(BaseModelWithConfig):
    name: str | None = None
    namespace: str | None = None
    prefix: str | None = None
    attribute: bool | None = None
    wrapped: bool | None = None


@dataclass
class ExternalDocumentation(BaseModelWithConfig):
    description: str | None = None
    url: str = ""


@dataclass
class Discriminator(BaseModelWithConfig):
    propertyName: str = ""
    mapping: dict[str, str] | None = None


@dataclass
class Schema(BaseModelWithConfig):
    type: SchemaType | list[SchemaType] | None = None
    properties: dict[str, Any] | None = None
    items: Any = None
    required: list[str] | None = None
    description: str | None = None
    example: Any = None
    examples: list[Any] | None = None


SchemaOrBool = Schema | bool


class Example(TypedDict, total=False):
    summary: str | None
    description: str | None
    value: Any | None
    externalValue: str | None


@dataclass
class APIKey(BaseModelWithConfig):
    name: str = ""
    in_: str = "query"
    description: str | None = None


APIKeyIn = Literal["query", "header", "cookie"]


@dataclass
class HTTPBase(BaseModelWithConfig):
    scheme: str = ""
    description: str | None = None


@dataclass
class HTTPBearer(HTTPBase):
    bearerFormat: str | None = None


@dataclass
class OAuthFlowPassword(BaseModelWithConfig):
    tokenUrl: str = ""
    scopes: dict[str, str] = field(default_factory=dict)


@dataclass
class OAuthFlowAuthorizationCode(BaseModelWithConfig):
    authorizationUrl: str = ""
    tokenUrl: str = ""
    refreshUrl: str | None = None
    scopes: dict[str, str] = field(default_factory=dict)


@dataclass
class OAuthFlows(BaseModelWithConfig):
    password: OAuthFlowPassword | None = None
    authorizationCode: OAuthFlowAuthorizationCode | None = None


@dataclass
class OAuth2(BaseModelWithConfig):
    flows: Any = field(default_factory=dict)
    description: str | None = None


@dataclass
class OpenIdConnect(BaseModelWithConfig):
    openIdConnectUrl: str = ""
    description: str | None = None
